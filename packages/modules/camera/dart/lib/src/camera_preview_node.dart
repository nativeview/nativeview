/// Pure-Dart reader for published `nve.camera.preview` ([CameraPreviewTable]) scene nodes.
library;

import 'package:nve_host/nve_host.dart';

/// Decoded presentation row of one `nve.camera.preview` node from a published [SceneReader].
final class CameraPreviewNode {
  const CameraPreviewNode({
    required this.nodeIndex,
    required this.sessionId,
    required this.fit,
    required this.mirror,
    required this.orientationLock,
  });

  final int nodeIndex;
  final int sessionId;
  final int fit;
  final int mirror;
  final int orientationLock;

  bool get isBound => sessionId != 0;

  /// Reads a row directly from an already-located `CameraPreviewTable` [TableReader].
  factory CameraPreviewNode.fromRow(TableReader table, int row, int nodeIndex) => CameraPreviewNode(
        nodeIndex: nodeIndex,
        sessionId: table.u32(row, CameraPreviewTable.sessionId),
        fit: table.enumValue(row, CameraPreviewTable.fit),
        mirror: table.enumValue(row, CameraPreviewTable.mirror),
        orientationLock: table.enumValue(row, CameraPreviewTable.orientationLock),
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
      other.orientationLock == orientationLock;

  @override
  int get hashCode => Object.hash(nodeIndex, sessionId, fit, mirror, orientationLock);
}
