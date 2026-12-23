/// Opt-in Flutter camera module (`packages/modules/camera/flutter/`):
///
/// - [FlutterCameraTextureRegistry] maps `sessionId -> Flutter textureId` + dimensions/orientation.
/// - [CameraTextureLayerPainter] plugs into `packages/backends/flutter`'s generic `NvTableLayerPainter`
///   to paint `CameraPreviewTable` nodes as zero-copy composited `TextureLayer`s in exact Z-order.
/// - [FlutterCameraChannelAdapter] bridges `DartCameraHost` control-plane methods over
///   `MethodChannel` to Android (`SurfaceProducer` + `AndroidCameraHost`) and Darwin
///   (`FlutterTexture` + `NativeViewCameraAppleCore`).
library;

export 'package:nativeview_camera_dart/nativeview_camera_dart.dart';

export 'src/preview.dart';
export 'src/texture_layer_painter.dart';
export 'src/texture_registry.dart';
export 'src/channel_adapter.dart';
