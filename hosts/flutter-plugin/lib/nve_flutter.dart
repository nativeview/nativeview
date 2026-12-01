/// Native View Engine Flutter host: a `libnve_runtime` surface rendered on Flutter's own
/// [Canvas] (zero PlatformViews) through `package:nve_host`'s `dart:ffi` runtime session.
///
/// - [NveCanvasController] owns one `RuntimeSession` (attach an app, pair, or replay `NVE2`).
/// - [NveCanvasView] lays the surface out, paints it, routes input, and exposes semantics.
/// - [NveDirectOsModules] registers the 6 Direct-FFI OS module leaves onto `NveRuntimeApi` v8.
/// - [NvePairedSurface] pairs with an `nve dev` server.
/// - [NveScenePainter] / [NveTablePainter] paint scene tables (extend with module painters).
library;

export 'package:nve_clipboard_dart/nve_clipboard_dart.dart';
export 'package:nve_filesystem_dart/nve_filesystem_dart.dart';
export 'package:nve_haptics_dart/nve_haptics_dart.dart';
export 'package:nve_host/nve_host.dart';
export 'package:nve_host/nve_host_ffi.dart';
export 'package:nve_linking_dart/nve_linking_dart.dart';
export 'package:nve_secure_store_dart/nve_secure_store_dart.dart';
export 'package:nve_system_env_dart/nve_system_env_dart.dart' hide TextDirection;

export 'src/adapters/clipboard_adapter.dart';
export 'src/adapters/common.dart';
export 'src/adapters/filesystem_adapter.dart';
export 'src/adapters/haptics_adapter.dart';
export 'src/adapters/linking_adapter.dart';
export 'src/adapters/system_env_adapter.dart';
export 'src/canvas_semantics.dart';
export 'src/draw_list_painter.dart';
export 'src/native_os_modules_ffi.dart';
export 'src/nve_canvas_controller.dart';
export 'src/nve_canvas_view.dart';
export 'src/nve_direct_os_modules.dart';
export 'src/nve_paired_surface.dart';
export 'src/scene_image_cache.dart';
export 'src/scene_painter.dart';
export 'src/svg_picture_painter.dart';
export 'src/scene_resources.dart';
export 'src/scene_style.dart';
export 'src/scene_tree.dart';
