/// Zero-dependency NV host runtime: XXH64 / Key64 on 32-bit halves, the `NvBinValue` codec,
/// word-table / scene readers, and the generated web-safe ABI constants and table specs. Pure Dart
/// (no `dart:ffi`, no `dart:io`), bit-identical on the Dart VM and on Dart-web. Native `dart:ffi`
/// structs live in `ffi.dart`.
library;

export 'src/codec/bin.dart';
export 'src/scene/box_borders.dart';
export 'src/scene/box_shape.dart';
export 'src/scene/builder.dart';
export 'src/scene/close_key_press.dart';
export 'src/scene/control_chrome.dart';
export 'src/scene/field_write.dart';
export 'src/scene/font_family.dart';
export 'src/scene/font_settings.dart';
export 'src/scene/text_highlights.dart';
export 'src/scene/text_res.dart';
export 'src/scene/resources.dart';
export 'src/runtime/direct_hybrid.dart';
export 'src/runtime/handle.dart';
export 'src/runtime/service_transport.dart';
export 'src/runtime/event_batch.dart';
export 'src/runtime/environment.dart';
export 'src/generated/nv_abi_const.generated.dart';
export 'src/generated/nv_box_shadows.generated.dart';
export 'src/generated/nv_display_corners_policy.generated.dart';
export 'src/generated/nv_filter_list.generated.dart';
export 'src/generated/nv_gesture_policy.generated.dart';
export 'src/generated/nv_press_policy.generated.dart';
export 'src/generated/nv_mask_image.generated.dart';
export 'src/generated/nv_tables.generated.dart';
export 'src/generated/scene_facts.generated.dart';
export 'src/runtime/hybrid.dart';
export 'src/runtime/memory_pressure.dart';
export 'src/codec/option_words.dart';
export 'src/codec/key64.dart' show Key64, read32LE, write32LE;
export 'src/scene/leaf_measure.dart';
export 'src/scene/overlay_focus_restore.dart';
export 'src/scene/overlay_slab.dart' show OverlayPressKind;
export 'src/scene/paragraph_measure.dart';
export 'src/scene/focus_press.dart';
export 'src/scene/reader.dart';
export 'src/scene/sticky.dart';
export 'src/scene/table_reader.dart';
export 'src/codec/utf8.dart' show decodeUtf8PreserveBom, encodeUtf8Strict, isValidUtf8, nvHexDigit, utf8EncodedLength;
export 'src/codec/wire.dart';
export 'src/codec/xxh64.dart';
