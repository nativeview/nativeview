/// Pure-Dart reader for published `nv.camera.preview` ([CameraPreviewTable]) scene nodes.
library;

import 'package:nativeview_host/nativeview_host.dart' show SceneReader, TableReader;
import 'package:nativeview_media_fit_dart/nativeview_media_fit_dart.dart'
    show NvFraming, NvImageFit, NvImageSampling, NvObjectPosition, NvViewBox;

import 'nv_camera_tables.generated.dart';

/// Maps `NvCameraResizeMode` (`cover=0, contain=1, fill=2, none=3, scaleDown=4`) to [NvImageFit].
int cameraResizeModeToImageFit(int fitMode) => switch (fitMode) {
      NvCameraResizeMode.contain => NvImageFit.contain,
      NvCameraResizeMode.fill => NvImageFit.fill,
      NvCameraResizeMode.none => NvImageFit.none,
      NvCameraResizeMode.scaleDown => NvImageFit.scaleDown,
      _ => NvImageFit.cover,
    };

/// Decoded presentation row of one `nv.camera.preview` node from a published [SceneReader].
final class CameraPreviewNode {
  const CameraPreviewNode({
    required this.nodeIndex,
    required this.sessionId,
    required this.fit,
    required this.mirror,
    required this.orientationLock,
    this.sampling = NvImageSampling.auto,
    this.positionX = 0.5,
    this.positionY = 0.5,
    this.viewX = 0.0,
    this.viewY = 0.0,
    this.viewW = 1.0,
    this.viewH = 1.0,
  });

  final int nodeIndex;
  final int sessionId;
  final int fit;
  final int mirror;
  final int orientationLock;
  final int sampling;
  final double positionX;
  final double positionY;
  final double viewX;
  final double viewY;
  final double viewW;
  final double viewH;

  bool get isBound => sessionId != 0;

  /// Shared `nativeview_media_fit_dart` framing decoded from this preview row.
  NvFraming get framing => NvFraming(
        cameraResizeModeToImageFit(fit),
        position: NvObjectPosition(positionX, positionY),
        viewBox: NvViewBox(viewX, viewY, viewW, viewH),
      );

  /// Reads a row directly from an already-located `CameraPreviewTable` [TableReader].
  factory CameraPreviewNode.fromRow(TableReader table, int row, int nodeIndex) => CameraPreviewNode(
        nodeIndex: nodeIndex,
        sessionId: table.u32(row, CameraPreviewTable.sessionId),
        fit: table.enumValue(row, CameraPreviewTable.fit),
        mirror: table.enumValue(row, CameraPreviewTable.mirror),
        orientationLock: table.enumValue(row, CameraPreviewTable.orientationLock),
        sampling: table.enumValue(row, CameraPreviewTable.sampling),
        positionX: table.f32(row, CameraPreviewTable.positionX),
        positionY: table.f32(row, CameraPreviewTable.positionY),
        viewX: table.f32(row, CameraPreviewTable.viewX),
        viewY: table.f32(row, CameraPreviewTable.viewY),
        viewW: table.f32(row, CameraPreviewTable.viewW),
        viewH: table.f32(row, CameraPreviewTable.viewH),
      );

  /// Looks up `CameraPreviewTable` in [scene] and decodes [nodeIndex]'s row, or `null` if absent.
  static CameraPreviewNode? readFromScene(SceneReader scene, int nodeIndex) {
    final table = scene.findTable(CameraPreviewTable.key);
    if (table == null) return null;
    final row = scene.rowOf(table, nodeIndex);
    if (row < 0) return null;
    return CameraPreviewNode.fromRow(table, row, nodeIndex);
  }

  @override
  bool operator ==(Object other) =>
      other is CameraPreviewNode &&
      other.nodeIndex == nodeIndex &&
      other.sessionId == sessionId &&
      other.fit == fit &&
      other.mirror == mirror &&
      other.orientationLock == orientationLock &&
      other.sampling == sampling &&
      other.positionX == positionX &&
      other.positionY == positionY &&
      other.viewX == viewX &&
      other.viewY == viewY &&
      other.viewW == viewW &&
      other.viewH == viewH;

  @override
  int get hashCode => Object.hash(
        nodeIndex,
        sessionId,
        fit,
        mirror,
        orientationLock,
        sampling,
        positionX,
        positionY,
        viewX,
        viewY,
        viewW,
        viewH,
      );
}
