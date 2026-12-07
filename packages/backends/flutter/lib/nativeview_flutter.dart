/// Native View Engine Flutter backend: a `libnv_runtime` surface rendered on Flutter's own
/// [Canvas] (zero PlatformViews) through `package:nativeview_host`'s `dart:ffi` runtime session.
///
/// - [NvCanvasController] owns one `RuntimeSession` (attach an app, pair, or replay `NV02`).
/// - [NvCanvasView] lays the surface out, paints it, routes input, and exposes semantics.
/// - [NvPairedSurface] pairs with an `nv dev` server.
/// - [NvScenePainter] / [NvTablePainter] / [NvTableLayerPainter] paint scene tables and layers.
///
/// For the 6 Direct-FFI OS modules (`NvDirectOsModules`, Flutter SDK adapters, and optional
/// `libnv_os_modules` C-ABI loader), use `package:nativeview_standard_flutter`
/// (`packages/packs/standard-flutter`).
library;

export 'package:nativeview_host/nativeview_host.dart';
export 'package:nativeview_host/ffi.dart';

export 'src/canvas_semantics.dart';
export 'src/canvas_controller.dart';
export 'src/canvas_view.dart';
export 'src/paired_surface.dart';
export 'src/scene_effects.dart' show NvAffine2D, nvBoxPath;
export 'src/scene_painter.dart';
export 'src/scene_style.dart';
export 'src/scene_tree.dart';
export 'src/table_overlay.dart';
