/// Zero-dependency NV host runtime: XXH64 / Key64 on 32-bit halves, the `NvBinValue` codec,
/// word-table / scene readers, and the generated web-safe ABI constants and table specs. Pure Dart
/// (no `dart:ffi`, no `dart:io`), bit-identical on the Dart VM and on Dart-web. Native `dart:ffi`
/// structs live in `ffi.dart`.
library;

export 'src/bin_codec.dart';
export 'src/close_key_press.dart';
export 'src/font_variations.dart';
export 'src/resources.dart';
export 'src/direct_hybrid.dart';
export 'src/event_batch.dart';
export 'src/generated/nv_abi_const.generated.dart';
export 'src/generated/nv_gesture_policy.generated.dart';
export 'src/generated/nv_tables.generated.dart';
export 'src/generated/scene_facts.generated.dart';
export 'src/hybrid_runtime.dart';
export 'src/key64.dart' show Key64, read32LE, write32LE;
export 'src/leaf_measure.dart';
export 'src/overlay_focus_restore.dart';
export 'src/overlay_slab.dart' show OverlayPressKind;
export 'src/press_focus.dart';
export 'src/scene_reader.dart';
export 'src/table_reader.dart';
export 'src/utf8.dart' show decodeUtf8PreserveBom, encodeUtf8Strict, isValidUtf8, utf8EncodedLength;
export 'src/wire_codec.dart';
export 'src/xxh64.dart';
