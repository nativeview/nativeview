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
  /// Called when attached and as the ambient accessibility preference changes.
  void setReducedMotion(bool reduced) {}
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

/// Subtree painting extension on [NvScenePainter] used by overlay hosts (such as context-menu
/// accessories) that float a live scene subtree inside a separate Flutter [OverlayEntry].
extension NvScenePainterSubtree on NvScenePainter {
  /// Paints the live subtree rooted at [nodeId] shifted so its own top-left sits at [origin].
  /// When [forceRootOpaque] is `true`, the root node paints at full opacity even if styled with
  /// `opacity: 0` off-screen.
  void paintSubtree(
    Canvas canvas,
    NvSceneTree tree,
    int nodeId,
    Offset origin, {
    NvSceneResources? resources,
    NvBoxShapeResolver? boxShapes,
    String? defaultFontFamily,
    double devicePixelRatio = 1.0,
    bool forceRootOpaque = false,
  }) {
    if (_painting || nodeId == 0) return;
    final s = tree.s;
    final idx = s.indexOf(nodeId);
    if (idx <= 0) return;
    final saveCount = canvas.getSaveCount();
    _painting = true;
    _forceOpaqueNodeIndex = forceRootOpaque ? idx : -1;
    try {
      _rawCanvas = canvas;
      _paintingContext = null;
      _tree = tree;
      _origin = origin;
      _resources = resources;
      _boxShapes = boxShapes ?? tree.boxShapes;
      _defaultFontFamily = defaultFontFamily;
      _suppressedNodes = null;
      _chromeOwnedNodes = null;
      _ctx = NvPaintContext._(
        canvas,
        tree,
        resources,
        defaultFontFamily: defaultFontFamily,
        devicePixelRatio: devicePixelRatio,
      );
      tree.walk(_walk);
      _ensureSlots(s);
      _typo = _typoSlot >= 0 ? s.tableAtSlot(_typoSlot) : null;
      _textTable = _textSlot >= 0 ? s.tableAtSlot(_textSlot) : null;
      _transform = _transformSlot >= 0 ? s.tableAtSlot(_transformSlot) : null;
      _painterDispatch.bindFrame(s);
      resources?.versions.observeScene(s);
      for (final p in _tablePainters) {
        p.onFrame(tree, resources);
      }
      _usedText.clear();
      _usedParagraphs.clear();
      final ancestors = <int>[];
      for (var cur = s.indexOf(s.parentId(idx)); cur > 0; cur = s.indexOf(s.parentId(cur))) {
        ancestors.add(cur);
        if (ancestors.length >= 64) break;
      }
      var inherited = NvTextStyle(fontFamily: defaultFontFamily);
      for (var i = ancestors.length - 1; i >= 0; i--) {
        inherited = inherited.resolve(s, _typo, ancestors[i], resources: _resources);
      }
      final shift = tree.rectOf(idx).topLeft;
      _node(idx, shift, false, inherited);
    } finally {
      canvas.restoreToCount(saveCount);
      _forceOpaqueNodeIndex = -1;
      _painterDispatch.clearFrame();
      _rawCanvas = _paintingContext = null;
      _typo = _textTable = _transform = null;
      _resources = null;
      _boxShapes = null;
      _defaultFontFamily = null;
      _suppressedNodes = _chromeOwnedNodes = null;
      _painting = false;
    }
  }
}
