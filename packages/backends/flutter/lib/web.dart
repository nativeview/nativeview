/// Web-safe (zero `dart:ffi`, zero `dart:io`) Native View Engine Flutter scene-painting API:
/// [NvScenePainter], [NvTablePainter], [NvTableLayerPainter], [NvSceneTree], [NvSceneResources],
/// [nvMapPlatformException], and pure-Dart `package:nativeview_host/nativeview_host.dart` readers.
library;

export 'package:nativeview_host/nativeview_host.dart';

export 'platform_errors.dart';
export 'src/scene_effects.dart' show NvAffine2D, NvBoxShapePaths, nvBoxPath, nvBoxShapePath;
export 'src/frame_dispose.dart';
export 'src/scene_authoring.dart';
export 'src/scene_painter.dart';
export 'src/scene_style.dart';
export 'src/scene_tree.dart';
export 'src/table_dispatch.dart' show NvRepaintNotifier, NvTableLeaf;
