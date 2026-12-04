/// Pure-Dart reader for published `nv.camera.preview` ([CameraPreviewTable]) scene nodes.
library;

import 'package:nativeview_host/nativeview_host.dart' show SceneReader, TableReader;
import 'package:nativeview_media_fit_dart/nativeview_media_fit_dart.dart' show NvImageSampling;

import 'nv_camera_tables.generated.dart';

/// Decoded presentation row of one `nv.camera.preview` node from a published [SceneReader].
final class CameraPreviewNode {
  const CameraPreviewNode({
    required this.nodeIndex,
    required this.sessionId,
    required this.fit,
    required this.mirror,
    required this.orientationLock,
    this.sampling = NvImageSampling.auto,
  });

  final int nodeIndex;
  final int sessionId;
  final int fit;
  final int mirror;
  final int orientationLock;
  final int sampling;

  bool get isBound => sessionId != 0;

  /// Reads a row directly from an already-located `CameraPreviewTable` [TableReader].
  factory CameraPreviewNode.fromRow(TableReader table, int row, int nodeIndex) => CameraPreviewNode(
        nodeIndex: nodeIndex,
        sessionId: table.u32(row, CameraPreviewTable.sessionId),
        fit: table.enumValue(row, CameraPreviewTable.fit),
        mirror: table.enumValue(row, CameraPreviewTable.mirror),
        orientationLock: table.enumValue(row, CameraPreviewTable.orientationLock),
        sampling: table.enumValue(row, CameraPreviewTable.sampling),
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
      other.sampling == sampling;

  @override
  int get hashCode => Object.hash(nodeIndex, sessionId, fit, mirror, orientationLock, sampling);
}
