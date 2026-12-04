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

export 'src/camera_texture_layer_painter.dart';
export 'src/camera_texture_registry.dart';
export 'src/flutter_camera_channel_adapter.dart';
