/// Flutter-side in-memory scene authoring: [SceneBuilder] with `Rect` geometry and [NvSceneTree]
/// output, plus a map-backed [NvSceneResources] for frames painted without a runtime session.
library;

import 'dart:typed_data' show Uint8List;
import 'dart:ui' show Rect;

import 'package:nativeview_host/nativeview_host.dart';

import 'scene_tree.dart';

/// [NvSceneResources] over an in-memory map of resource id → `(kind, payload)`, with strict kind
/// checking.
final class InMemorySceneResources implements NvSceneResources {
  InMemorySceneResources([Map<int, (Key64, Uint8List)>? map]) : map = map ?? <int, (Key64, Uint8List)>{};

  final Map<int, (Key64, Uint8List)> map;

  @override
  final ResourceVersions versions = ResourceVersions();

  void setPayload(int resourceId, Key64 kind, Uint8List bytes) => map[resourceId] = (kind, bytes);

  @override
  Uint8List? payload(int resourceId, {required Key64 expectedKind}) {
    final entry = map[resourceId];
    return entry != null && entry.$1 == expectedKind ? entry.$2 : null;
  }
}

extension NvSceneBuilderGeometry on SceneBuilder {
  /// Adds a node at [rect] under [parent] (`0` = root) and returns its index (= raw `NodeId`).
  int node(Rect rect, {int parent = 0, bool inline = false}) =>
      addNode(rect.left, rect.top, rect.width, rect.height, parent: parent, inline: inline);

  /// Appends an open `NvOverlayItem` for [index] at viewport [rect] (see [SceneBuilder.addOverlay]).
  void overlay(int index, Rect rect, {int flags = 0, int layer = 1, int backdropColor = 0x8C2A170F, int anchor = 0}) =>
      addOverlay(index, rect.left, rect.top, rect.width, rect.height,
          flags: flags, layer: layer, backdropColor: backdropColor, anchor: anchor);

  NvSceneTree tree({
    Key64 frameId = const Key64(1, 0),
    int sceneEpoch = 0,
    List<int> dirtyResources = const <int>[],
    NvSceneResources? resources,
  }) =>
      NvSceneTree(build(frameId: frameId, sceneEpoch: sceneEpoch, dirtyResources: dirtyResources), resources: resources);
}
