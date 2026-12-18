part of 'scene_painter.dart';

/// Everything a [NvTablePainter] or [NvTableLayerPainter] may use while painting one node.
final class NvPaintContext {
  NvPaintContext._(this._canvas, this.tree, this.resources, {this.paintingContext, this.defaultFontFamily, this.devicePixelRatio = 1.0});

  final Canvas? _canvas;
  final PaintingContext? paintingContext;
  final NvSceneTree tree;
  final NvSceneResources? resources;
  final String? defaultFontFamily;
  final double devicePixelRatio;

  /// Resolved inherited `Typography` style of the node currently being painted.
  NvTextStyle textStyle = const NvTextStyle();

  Canvas get canvas => paintingContext?.canvas ?? _canvas!;
}

/// Paints the leaf content of nodes carrying a module table (keyed by its `Key64`).
abstract class NvTablePainter implements NvTableLeaf {
  Listenable? get repaint => null;
  /// Called once per painted frame even when zero rows of [tableKey] are painted, so stateful
  /// painters can advance per-frame caches and resource version trackers without false gaps.
  void onFrame(NvSceneTree tree, NvSceneResources? resources) {}
  /// Optional fallback semantic label for nodes carrying [tableKey] when no explicit
  /// `Accessibility.label` is set.
  String? semanticLabel(SceneReader scene, TableReader table, int row, int index) => null;
  /// Optional fallback semantic value for nodes carrying [tableKey] when no explicit
  /// `Accessibility.value_text` is set.
  String? semanticValue(SceneReader scene, TableReader table, int row, int index) => null;
  /// Whether nodes carrying [tableKey] expose the Flutter `isImage` semantics flag by default.
  bool isSemanticImage(SceneReader scene, TableReader table, int row, int index) => false;
  /// Whether nodes carrying [tableKey] expose the Flutter `isTextField` semantics flag by default.
  bool isSemanticTextField(SceneReader scene, TableReader table, int row, int index) => false;
  /// When `true`, [NvScenePainter] skips `nv.visual` background/border so this painter owns chrome.
  bool ownsBoxChrome(NvSceneTree tree, TableReader table, int row, int index) => false;
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius);
  /// Trims non-essential cached resources in response to OS memory pressure.
  void onMemoryPressure(NvMemoryPressureLevel level) {}
  void dispose() {}
}

/// Paints module-table nodes that emit composited Flutter [Layer]s (such as external GPU
/// `TextureLayer`s) in exact scene Z-order with clips, transforms, opacity, and overlays.
abstract interface class NvTableLayerPainter implements NvTableLeaf {
  Listenable? get repaint;
  void paintLayer(PaintingContext context, NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius);
}
