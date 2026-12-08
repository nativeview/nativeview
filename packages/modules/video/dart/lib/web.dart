/// Pure-Dart web-safe Video types, URI/rate/volume policy, table metadata, platform backend
/// contracts, and deterministic in-memory backend (zero `dart:ffi`, zero `dart:io`).
library;

export 'package:nativeview_media_fit_dart/nativeview_media_fit_dart.dart' show NvImageSampling;

export 'src/in_memory_backend.dart';
export 'src/nv_video_policy.generated.dart';
export 'src/nv_video_tables.generated.dart';
export 'src/platform_backend.dart';
export 'src/uri_policy.dart';
export 'src/video_hybrid_types.generated.dart';
