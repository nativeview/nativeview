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

/// Resolved per-node values painted by [NvTriggerBoxTablePainter].
final class NvTriggerBox {
  const NvTriggerBox(
    this.chrome,
    this.bgRgba,
    this.borderRgba,
    this.borderWidth,
    this.radius,
    this.dimDisabled,
    this.text,
    this.textRgba,
    this.iconRgba,
  );

  final NvControlChrome chrome;
  final int bgRgba, borderRgba, textRgba, iconRgba;
  final double borderWidth, radius;
  final bool dimDisabled;
  final String text;
}

/// Shared rounded trigger-box [NvTablePainter] (background, inset border, RTL-aware trailing glyph,
/// clipped single-line text, single-`saveLayer` disabled dimming, and visual-child deferral).
abstract class NvTriggerBoxTablePainter extends NvTablePainter {
  final Paint fillPaint = Paint()..style = PaintingStyle.fill..isAntiAlias = true;
  final Paint strokePaint = Paint()..style = PaintingStyle.stroke..strokeCap = StrokeCap.round..isAntiAlias = true;

  FieldSpec get labelField;
  double get disabledOpacity;
  double get paddingX;
  double get iconSize;

  NvTriggerBox resolveTrigger(NvSceneTree tree, TableReader table, int row, int index);
  void drawGlyph(Canvas canvas, double cx, double cy, double size, int colorRgba);

  @override
  bool ownsBoxChrome(NvSceneTree tree, TableReader table, int row, int index) => !tree.hasVisualChildren(index);

  @override
  String? semanticLabel(SceneReader scene, TableReader table, int row, int index) {
    final label = scene.str(table, row, labelField);
    return label.isEmpty ? null : label;
  }

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    if (!rect.width.isFinite || !rect.height.isFinite || rect.width <= 0.0 || rect.height <= 0.0) return;
    if (ctx.tree.hasVisualChildren(index)) return;
    final box = resolveTrigger(ctx.tree, table, row, index);
    final w = rect.width, h = rect.height;
    final halfMin = (w < h ? w : h) * 0.5;
    final r = box.radius < halfMin ? box.radius : halfMin;
    final canvas = ctx.canvas;
    canvas.save();
    try {
      if (box.dimDisabled) canvas.saveLayer(rect, Paint()..color = Color.fromRGBO(0, 0, 0, disabledOpacity));
      try {
        if (((box.bgRgba >>> 24) & 0xFF) > 0) {
          fillPaint.color = nvColor(box.bgRgba);
          canvas.drawRRect(RRect.fromRectAndRadius(rect, Radius.circular(r)), fillPaint);
        }
        final maxBw = (w < h ? w : h) * 0.25;
        final bw = box.borderWidth < maxBw ? box.borderWidth : maxBw;
        if (bw > 0.0 && ((box.borderRgba >>> 24) & 0xFF) > 0) {
          final half = bw * 0.5;
          final innerR = r > half ? r - half : 0.0;
          strokePaint..strokeWidth = bw..color = nvColor(box.borderRgba);
          canvas.drawRRect(
            RRect.fromRectAndRadius(
              Rect.fromLTWH(rect.left + half, rect.top + half, w > bw ? w - bw : 0.0, h > bw ? h - bw : 0.0),
              Radius.circular(innerR),
            ),
            strokePaint,
          );
        }
        final inset = (paddingX + bw) < w * 0.5 ? (paddingX + bw) : w * 0.5;
        final availW = w > inset * 2.0 ? w - inset * 2.0 : 0.0;
        final capSz = h * 0.6 < availW ? h * 0.6 : availW;
        final iconSz = iconSize < capSz ? iconSize : capSz;
        final iconGap = 6.0 < w * 0.1 ? 6.0 : w * 0.1;
        final isRtl = box.chrome.isRtl;
        final double iconCx, textLeft, textRight;
        if (isRtl) {
          iconCx = rect.left + inset + iconSz * 0.5;
          final tl = rect.left + inset + iconSz + iconGap;
          textLeft = tl < rect.right - inset ? tl : rect.right - inset;
          textRight = rect.right - inset > textLeft ? rect.right - inset : textLeft;
        } else {
          iconCx = rect.right - inset - iconSz * 0.5;
          textLeft = rect.left + inset;
          final tr = rect.right - inset - iconSz - iconGap;
          textRight = tr > textLeft ? tr : textLeft;
        }
        if (iconSz >= 6.0) drawGlyph(canvas, iconCx, rect.top + h * 0.5, iconSz, box.iconRgba);
        final textW = textRight > textLeft ? textRight - textLeft : 0.0;
        if (box.text.isNotEmpty && textW > 0.0 && ((box.textRgba >>> 24) & 0xFF) > 0) {
          final tp = TextPainter(
            text: TextSpan(
              text: box.text,
              style: TextStyle(
                color: nvColor(box.textRgba),
                fontSize: box.chrome.fontSize,
                fontWeight: nvFontWeight(box.chrome.fontWeight),
                fontFamily: ctx.defaultFontFamily,
              ),
            ),
            maxLines: 1,
            ellipsis: '\u2026',
            textDirection: isRtl ? TextDirection.rtl : TextDirection.ltr,
          )..layout(maxWidth: textW);
          final tx = isRtl ? (textRight - tp.width > textLeft ? textRight - tp.width : textLeft) : textLeft;
          final ty = rect.top + (h > tp.height ? (h - tp.height) * 0.5 : 0.0);
          canvas.save();
          canvas.clipRect(Rect.fromLTRB(textLeft, rect.top, textRight, rect.bottom));
          tp.paint(canvas, Offset(tx, ty));
          canvas.restore();
          tp.dispose();
        }
      } finally {
        if (box.dimDisabled) canvas.restore();
      }
    } finally {
      canvas.restore();
    }
  }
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
