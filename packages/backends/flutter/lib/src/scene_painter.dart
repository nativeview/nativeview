/// Paints a published `libnv_runtime` scene onto a Flutter [Canvas] straight from its tables:
/// `Visual` (fill, border, radius, opacity, visibility, overflow clip, z-order), `Transform`,
/// inherited `Typography`, `TextContent`, scroll shifts, and module tables dispatched via
/// 128-slot dense [NvTablePainter] / [NvTableLayerPainter] tables.
library;

import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/foundation.dart' show Listenable;
import 'package:flutter/rendering.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'scene_effects.dart';
import 'scene_style.dart';
import 'scene_text_keys.dart';
import 'scene_tree.dart';
import 'table_dispatch.dart';

export 'scene_tree.dart' show NvSceneResources;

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
abstract class NvTablePainter {
  Key64 get tableKey;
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
abstract interface class NvTableLayerPainter {
  Key64 get tableKey;
  Listenable? get repaint;
  void paintLayer(PaintingContext context, NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius);
}

/// Retained-free scene painter; keeps only a per-paint text layout cache.
final class NvScenePainter {
  NvScenePainter({List<NvTablePainter>? tablePainters, List<NvTableLayerPainter>? layerPainters, bool ownsTablePainters = true})
      : _ownsTablePainters = ownsTablePainters,
        _tablePainters = List<NvTablePainter>.unmodifiable(tablePainters ?? const <NvTablePainter>[]),
        _layerPainters = List<NvTableLayerPainter>.unmodifiable(layerPainters ?? const <NvTableLayerPainter>[]) {
    _painterDispatch = NvSlotDispatch<NvTablePainter>(_tablePainters, _tablePainterKey);
    _layerDispatch = NvSlotDispatch<NvTableLayerPainter>(_layerPainters, _layerPainterKey);
  }

  static Key64 _tablePainterKey(NvTablePainter p) => p.tableKey;
  static Key64 _layerPainterKey(NvTableLayerPainter p) => p.tableKey;

  /// Reused for every solid fill (overlay scrims from the item's `backdrop_color`, backgrounds,
  /// opacity layers): painting allocates no `Paint` per node or per frame.
  final Paint _fill = Paint();
  /// Reused for every box border stroke (zero per-node `Paint` allocation).
  final Paint _border = Paint()..style = PaintingStyle.stroke;
  /// Reused for every layout-neutral CSS outline stroke (zero per-node `Paint` allocation).
  final Paint _outline = Paint()..style = PaintingStyle.stroke;
  final NvSceneEffectsPainter _effects = NvSceneEffectsPainter();

  final bool _ownsTablePainters;
  List<NvTablePainter> _tablePainters;
  List<NvTableLayerPainter> _layerPainters;
  List<NvTablePainter> get tablePainters => _tablePainters;
  List<NvTableLayerPainter> get layerPainters => _layerPainters;
  final Map<NvTextKey, TextPainter> _text = <NvTextKey, TextPainter>{};
  final Set<NvTextKey> _usedText = <NvTextKey>{};
  final Map<NvParagraphKey, TextPainter> _paragraphs = <NvParagraphKey, TextPainter>{};
  final Set<NvParagraphKey> _usedParagraphs = <NvParagraphKey>{};
  bool _disposed = false;

  bool get isDisposed => _disposed;
  bool get hasLayerPainters => _layerPainters.isNotEmpty;

  /// Replaces registered module painters in place while keeping cached text layouts intact.
  /// Duplicate `tableKey`s throw [ArgumentError] before mutating state. When `ownsTablePainters` is
  /// `true`, replaced table painters no longer in [tablePainters] are disposed.
  void updatePainters({List<NvTablePainter>? tablePainters, List<NvTableLayerPainter>? layerPainters}) {
    final nextTable = List<NvTablePainter>.unmodifiable(tablePainters ?? const <NvTablePainter>[]);
    final nextLayer = List<NvTableLayerPainter>.unmodifiable(layerPainters ?? const <NvTableLayerPainter>[]);
    final nextPainterDispatch = NvSlotDispatch<NvTablePainter>(nextTable, _tablePainterKey);
    final nextLayerDispatch = NvSlotDispatch<NvTableLayerPainter>(nextLayer, _layerPainterKey);
    final prevTable = _tablePainters;
    _tablePainters = nextTable;
    _layerPainters = nextLayer;
    _painterDispatch = nextPainterDispatch;
    _layerDispatch = nextLayerDispatch;
    _slotsResolved = false;
    if (_ownsTablePainters) {
      for (final prev in prevTable) { if (!nextTable.any((p) => identical(p, prev))) prev.dispose(); }
    }
  }

  /// Visit marks reused by every paint walk (epoch-stamped, no per-paint allocation).
  final NvTreeWalk _walk = NvTreeWalk();

  // Borrowed for one [paint] call only (the tree's reader is valid inside `withScene`).
  Canvas? _rawCanvas;
  PaintingContext? _paintingContext;
  Canvas get _canvas => _paintingContext?.canvas ?? _rawCanvas!;
  late NvSceneTree _tree;
  late Offset _origin;
  late NvPaintContext _ctx;
  bool _painting = false;
  NvSceneResources? _resources;
  NvBoxShapeResolver? _boxShapes;
  String? _defaultFontFamily;
  Set<int>? _suppressedNodes, _chromeOwnedNodes;
  TableReader? _typo, _textTable, _transform;
  late NvSlotDispatch<NvTablePainter> _painterDispatch;
  late NvSlotDispatch<NvTableLayerPainter> _layerDispatch;

  int _typoSlot = -1, _textSlot = -1, _transformSlot = -1;
  int _resolvedEpoch = -1;
  int _resolvedLayoutHash = 0;
  bool _slotsResolved = false;

  void _ensureSlots(SceneReader s) {
    if (_slotsResolved && _resolvedEpoch == s.sceneEpoch && _resolvedLayoutHash == s.tableLayoutHash) return;
    _resolvedEpoch = s.sceneEpoch;
    _resolvedLayoutHash = s.tableLayoutHash;
    _slotsResolved = true;

    _typoSlot = s.findTable(TypographyTable.key)?.slot ?? -1;
    _textSlot = s.findTable(TextTable.key)?.slot ?? -1;
    _transformSlot = s.findTable(TransformTable.key)?.slot ?? -1;
    _painterDispatch.resolve(s);
    _layerDispatch.resolve(s);
  }

  /// Paints [tree] with the surface origin at [origin] onto a raw [Canvas].
  void paint(Canvas canvas, NvSceneTree tree, Offset origin,
          {NvSceneResources? resources, NvBoxShapeResolver? boxShapes, String? defaultFontFamily, Set<int>? suppressedNodes, Set<int>? chromeOwnedNodes, double devicePixelRatio = 1.0}) =>
      _runPaint(canvas, null, tree, origin, resources, boxShapes, defaultFontFamily, suppressedNodes, chromeOwnedNodes, devicePixelRatio);

  /// Paints [tree] with a composited [PaintingContext] so [layerPainters] can emit `Layer`s
  /// (e.g. `TextureLayer`) and `backdrop-filter`s become `BackdropFilterLayer`s, in exact scene
  /// Z-order; falls back to the zero-layer [paint] path when the frame carries neither active
  /// layer-painter tables nor a backdrop filter.
  void paintWithContext(PaintingContext context, NvSceneTree tree, Offset origin,
      {NvSceneResources? resources, NvBoxShapeResolver? boxShapes, String? defaultFontFamily, Set<int>? suppressedNodes, Set<int>? chromeOwnedNodes, double devicePixelRatio = 1.0}) {
    final s = tree.s;
    _ensureSlots(s);
    final active = _layerDispatch.hasAnyLiveRows(s) || hasBackdropFilter(s);
    _runPaint(active ? null : context.canvas, active ? context : null, tree, origin, resources, boxShapes, defaultFontFamily,
        suppressedNodes, chromeOwnedNodes, devicePixelRatio);
  }

  /// Whether a `Visual` row carries a `backdrop-filter` (which only a layer can paint).
  static bool hasBackdropFilter(SceneReader s) {
    final v = s.findTable(VisualTable.key);
    if (v == null) return false;
    for (var r = 0; r < v.rowCount; r++) {
      if (v.resource(r, VisualTable.backdropFilter) != 0) return true;
    }
    return false;
  }

  static void _pruneCache<K>(Map<K, TextPainter> cache, Set<K> used) => cache.removeWhere((k, p) {
        final stale = !used.contains(k);
        if (stale) p.dispose();
        return stale;
      });

  void _runPaint(Canvas? canvas, PaintingContext? pc, NvSceneTree tree, Offset origin,
      NvSceneResources? resources, NvBoxShapeResolver? boxShapes, String? defaultFontFamily, Set<int>? suppressedNodes, Set<int>? chromeOwnedNodes, double devicePixelRatio) {
    final root = tree.root;
    if (root < 0 || _painting) return;
    final saveCount = canvas?.getSaveCount();
    _painting = true;
    try {
      final s = tree.s;
      _rawCanvas = canvas; _paintingContext = pc; _tree = tree; _origin = origin;
      _resources = resources; _boxShapes = boxShapes ?? tree.boxShapes; _defaultFontFamily = defaultFontFamily;
      _suppressedNodes = suppressedNodes; _chromeOwnedNodes = chromeOwnedNodes;
      _ctx = NvPaintContext._(canvas, tree, resources, paintingContext: pc, defaultFontFamily: defaultFontFamily, devicePixelRatio: devicePixelRatio);
      tree.walk(_walk);
      _ensureSlots(s);
      _typo = _typoSlot >= 0 ? s.tableAtSlot(_typoSlot) : null;
      _textTable = _textSlot >= 0 ? s.tableAtSlot(_textSlot) : null;
      _transform = _transformSlot >= 0 ? s.tableAtSlot(_transformSlot) : null;
      _painterDispatch.bindFrame(s);
      if (pc != null) _layerDispatch.bindFrame(s);
      resources?.versions.observeScene(s);
      for (final p in _tablePainters) { p.onFrame(tree, resources); }
      _usedText.clear(); _usedParagraphs.clear();
      final baseStyle = NvTextStyle(fontFamily: defaultFontFamily);
      _node(root, Offset.zero, false, baseStyle);
      final ov = s.overlays;
      for (var k = 0; k < ov.count; k++) {
        if (ov.hasBackdropScrim(k)) _canvas.drawRect(tree.rectOf(root).shift(origin), _fill..color = Color(ov.backdropArgb(k)));
        final ovIdx = s.indexOf(ov.nodeId(k));
        _node(ovIdx, Offset(s.x(ovIdx) - ov.x(k), s.y(ovIdx) - ov.y(k)), false, baseStyle);
      }
      _pruneCache(_text, _usedText);
      _pruneCache(_paragraphs, _usedParagraphs);
    } finally {
      // Balanced canvas even when a malformed scene throws mid-tree; no borrowed reader escapes.
      if (saveCount != null) canvas!.restoreToCount(saveCount);
      _painterDispatch.clearFrame();
      _layerDispatch.clearFrame();
      _rawCanvas = _paintingContext = null; _typo = _textTable = _transform = null;
      _resources = null; _boxShapes = null; _defaultFontFamily = null; _suppressedNodes = _chromeOwnedNodes = null; _painting = false;
    }
  }

  void _withContext(PaintingContext c, VoidCallback fn) {
    final prevPc = _paintingContext, prevCtx = _ctx;
    _paintingContext = c;
    _ctx = NvPaintContext._(null, _tree, _resources, paintingContext: c, defaultFontFamily: _defaultFontFamily, devicePixelRatio: prevCtx.devicePixelRatio);
    try {
      fn();
    } finally {
      _paintingContext = prevPc;
      _ctx = prevCtx;
    }
  }

  void _node(int index, Offset shift, bool parentHidden, NvTextStyle inherited) {
    final t = _tree, s = t.s;
    if (!_walk.enter(index) || t.isDisplayNone(index)) return;
    final v = t.visual;
    final vr = s.rowOf(v, index);
    final hidden = vr < 0
        ? parentHidden
        : switch (v!.enumValue(vr, VisualTable.visibility)) {
            NvVisibility.visible => false,
            NvVisibility.hidden => true,
            _ => parentHidden,
          };
    final opacity = vr < 0 ? 1.0 : v!.f32(vr, VisualTable.opacity).clamp(0.0, 1.0);
    if (opacity <= 0.001) return;
    final rect = t.rectOf(index).shift(_origin - shift);
    final tr = s.rowOf(_transform, index);
    final radius = vr < 0 ? 0.0 : math.max(0.0, v!.f32(vr, VisualTable.borderRadius));
    final borderShapeBytes = vr >= 0 ? _boxShapeBytes(v!, vr, VisualTable.borderShape) : null;
    final borderShapePath = (borderShapeBytes != null && _boxShapes != null && rect.width > 0 && rect.height > 0)
        ? _effects.shapes.resolve(_boxShapes, borderShapeBytes, rect) : null;
    final continuous = borderShapePath == null && vr >= 0 && v!.enumValue(vr, VisualTable.cornerCurve) == NvCornerCurve.continuous && radius > 0.0;
    final rrect = RRect.fromRectAndRadius(rect, Radius.circular(radius));
    final shapePath = borderShapePath ?? (continuous ? nvBoxPath(rect, radius, true) : null);
    // `clip_path` resolves through the same kernel; a collapsed shape clips everything.
    final clipShapeBytes = vr >= 0 ? _boxShapeBytes(v!, vr, VisualTable.clipPath) : null;
    final clipShapePath = (clipShapeBytes != null && _boxShapes != null && rect.width > 0 && rect.height > 0)
        ? (_effects.shapes.resolve(_boxShapes, clipShapeBytes, rect) ?? Path()) : null;
    final style = inherited.resolve(s, _typo, index);

    // Padding-box path. With a border_shape, `null` means the border (>= min(w, h) / 2) collapsed
    // it: there is no padding box, so inset shadows and clipped children paint nothing.
    Path? innerShapePath;
    var innerResolved = false;
    Path? resolveInnerShapePath() {
      if (borderShapePath == null || borderShapeBytes == null) return shapePath;
      if (innerResolved) return innerShapePath;
      innerResolved = true;
      final bw = v!.f32(vr, VisualTable.borderWidth);
      return innerShapePath = (bw.isFinite && bw > 0.0)
          ? _effects.shapes.resolve(_boxShapes, borderShapeBytes, rect, insetPx: bw)
          : borderShapePath;
    }
    final innerCollapsed = borderShapePath != null && resolveInnerShapePath() == null;

    void paintContent() {
      if (!hidden && rect.width > 0 && rect.height > 0) {
        final shadows = vr >= 0 ? _boxShadows(v!, vr) : null;
        if (shadows != null) {
          _effects.paintOuterShadows(_canvas, rect, rrect, radius, shadows,
              shapePath: borderShapePath, shapeBytes: borderShapeBytes, boxShapes: _boxShapes);
        }
        final skipBoxChrome = _nodeOwnsBoxChrome(s, index);
        if (vr >= 0) nvPaintBackdropFilter(_paintingContext, _resources, v!, vr, rrect);
        if (vr >= 0 && !skipBoxChrome) _paintBackground(v!, vr, rect, rrect, shapePath);
        if (shadows != null && !innerCollapsed) {
          _effects.paintInsetShadows(_canvas, rect, radius, v!.f32(vr, VisualTable.borderWidth), shadows,
              innerShapePath: borderShapePath != null ? resolveInnerShapePath() : null,
              shapeBytes: borderShapeBytes, boxShapes: _boxShapes);
        }
        _leaf(index, rect, rrect, radius, style);
        if (vr >= 0 && !skipBoxChrome) _boxBorder(v!, vr, rect, radius, continuous, borderShapePath);
      }
      final kids = t.paintOrder(index);
      if (kids.isNotEmpty) {
        final scrollShift = t.scrollShift(index);
        final childShift = shift + scrollShift;
        void paintKids() { for (final kid in kids) { _node(kid, childShift, hidden, style); } }

        NvFadingEdgeStops? fadeX, fadeY;
        final sr = s.rowOf(t.scroll, index);
        if (sr >= 0 && rect.width > 0 && rect.height > 0) {
          final fadeLen = t.scroll!.f32(sr, ScrollTable.fadingEdgeLength);
          if (fadeLen.isFinite && fadeLen > 0.0) {
            final axes = t.scroll!.enumValue(sr, ScrollTable.axes);
            final content = t.contentSize(index);
            final stops = nvResolveScrollFadingStops(
              scrollX: scrollShift.dx,
              scrollY: scrollShift.dy,
              contentW: content.width,
              contentH: content.height,
              viewportW: rect.width,
              viewportH: rect.height,
              fadingEdgeLength: fadeLen,
              allowX: axes == NvScrollAxes.horizontal || axes == NvScrollAxes.both,
              allowY: axes == NvScrollAxes.vertical || axes == NvScrollAxes.both,
            );
            fadeX = stops.x;
            fadeY = stops.y;
          }
        }
        void paintKidsWithFade() {
          if (fadeX == null && fadeY == null) { paintKids(); return; }
          if (_paintingContext case final pc?) {
            void pushX(PaintingContext c, Offset _) {
              if (fadeX != null) {
                c.pushLayer(
                  ShaderMaskLayer(
                    shader: nvFadingEdgeShader(Offset.zero, Offset(rect.width, 0), fadeX),
                    maskRect: rect,
                    blendMode: BlendMode.dstIn,
                  ),
                  (cc, _) => _withContext(cc, paintKids),
                  Offset.zero,
                  childPaintBounds: rect,
                );
              } else {
                _withContext(c, paintKids);
              }
            }
            if (fadeY != null) {
              pc.pushLayer(
                ShaderMaskLayer(
                  shader: nvFadingEdgeShader(Offset.zero, Offset(0, rect.height), fadeY),
                  maskRect: rect,
                  blendMode: BlendMode.dstIn,
                ),
                pushX,
                Offset.zero,
                childPaintBounds: rect,
              );
            } else {
              pushX(pc, Offset.zero);
            }
            return;
          }
          _canvas.saveLayer(rect, _fill..color = const Color(0xFFFFFFFF));
          paintKids();
          _effects.paintFadingEdgeMask(_canvas, rect, stopsX: fadeX, stopsY: fadeY);
          _canvas.restore();
        }

        if (!t.clipsChildren(index)) {
          paintKidsWithFade();
        } else if (innerCollapsed) {
          // No padding box to show clipped children in.
        } else if (_paintingContext case final pc?) {
          final childClip = resolveInnerShapePath();
          if (childClip != null) {
            pc.pushClipPath(true, Offset.zero, rect, childClip, (c, _) => _withContext(c, paintKidsWithFade));
          } else {
            pc.pushClipRRect(true, Offset.zero, rect, rrect, (c, _) => _withContext(c, paintKidsWithFade));
          }
        } else {
          final childClip = resolveInnerShapePath();
          _canvas.save();
          if (childClip != null) { _canvas.clipPath(childClip); } else { _canvas.clipRRect(rrect); }
          paintKidsWithFade();
          _canvas.restore();
        }
      }
      // Paint CSS outline after children (and outside child clip) so inset outlines remain
      // visible above opaque child cells and outward outlines are never clipped by `clipsChildren`.
      if (!hidden && vr >= 0 && rect.width > 0 && rect.height > 0) {
        _boxOutline(v!, vr, rect, radius, continuous, borderShapeBytes);
      }
    }

    if (_paintingContext case final pc?) {
      void runClip(PaintingContext c, Offset _) => clipShapePath != null
          ? c.pushClipPath(true, Offset.zero, rect, clipShapePath, (cc, _) => _withContext(cc, paintContent))
          : _withContext(c, paintContent);
      void runTransform(PaintingContext c, Offset _) => tr >= 0
          ? c.pushTransform(true, Offset.zero, Matrix4.fromFloat64List(_matrix(_transform!, tr, rect)), runClip)
          : runClip(c, Offset.zero);
      final filter = vr < 0 ? null : nvVisualImageFilter(_resources, v!, vr, VisualTable.filter);
      void runFilter(PaintingContext c, Offset o) =>
          filter == null ? runTransform(c, o) : c.pushLayer(ImageFilterLayer(imageFilter: filter), runTransform, Offset.zero);
      opacity < 0.999 ? pc.pushOpacity(Offset.zero, (opacity * 255).round().clamp(0, 255), runFilter) : runFilter(pc, Offset.zero);
      return;
    }

    var saves = 0;
    if (opacity < 0.999) {
      _canvas.saveLayer(null, _fill..color = Color.fromRGBO(0, 0, 0, opacity));
      saves++;
    }
    if (tr >= 0) {
      _canvas..save()..transform(_matrix(_transform!, tr, rect));
      saves++;
    }
    if (clipShapePath != null) {
      _canvas..save()..clipPath(clipShapePath);
      saves++;
    }
    if ((vr < 0 ? null : nvVisualImageFilter(_resources, v!, vr, VisualTable.filter)) case final f?) {
      _canvas.saveLayer(null, Paint()..imageFilter = f);
      saves++;
    }
    paintContent();
    for (; saves > 0; saves--) { _canvas.restore(); }
  }

  Float64List _matrix(TableReader tf, int row, Rect rect) =>
      nvMatrix4FromAffine(nvSurfaceTransformMatrix(tf, row, rect));

  NvBoxShadowsView? _boxShadows(TableReader v, int row) {
    final res = _resources;
    if (res == null) return null;
    final id = v.resource(row, VisualTable.boxShadows);
    if (id == 0) return null;
    final bytes = res.payload(id, expectedKind: VisualTable.boxShadowsResourceKind);
    return bytes == null ? null : NvBoxShadowsView.tryDecode(bytes);
  }

  /// Active `nv.res.box_shape` bytes of `Visual` resource column [col] (`clipPath` / `borderShape`).
  Uint8List? _boxShapeBytes(TableReader v, int row, FieldSpec col) {
    final res = _resources;
    return res == null ? null : nvVisualBoxShapeBytes(res, v, row, col);
  }

  void _paintBackground(TableReader v, int row, Rect rect, RRect rrect, Path? continuousPath) {
    final fillId = v.resource(row, VisualTable.backgroundFill);
    if (fillId != 0 && _resources != null) {
      final bytes = _resources!.payload(fillId, expectedKind: VisualTable.backgroundFillResourceKind);
      final fill = bytes == null ? null : NvBackgroundFillView.tryDecode(bytes);
      if (fill != null) {
        _effects.paintBackgroundFill(_canvas, rect, rrect, fill, _fill, continuousPath: continuousPath);
        return;
      }
    }
    final bg = v.color(row, VisualTable.background).packed;
    if ((bg >>> 24) != 0) {
      if (continuousPath != null) { _canvas.drawPath(continuousPath, _fill..color = nvColor(bg)); }
      else { _canvas.drawRRect(rrect, _fill..color = nvColor(bg)); }
    }
  }

  void _boxBorder(TableReader v, int row, Rect rect, double radius, bool continuous, Path? borderShapePath) {
    final bw = v.f32(row, VisualTable.borderWidth), bc = v.color(row, VisualTable.borderColor).packed;
    if (bw > 0 && (bc >>> 24) != 0) {
      if (borderShapePath != null) { _effects.paintBorderShapeInnerBorder(_canvas, borderShapePath, _border, bw, bc); return; }
      final inset = rect.width > bw && rect.height > bw ? bw / 2 : 0.0;
      final r = math.max(0.0, radius - inset);
      final paint = _border..strokeWidth = bw..strokeJoin = StrokeJoin.miter..strokeCap = StrokeCap.butt..color = nvColor(bc);
      if (continuous && r > 0.0) { _canvas.drawPath(nvBoxPath(rect.deflate(inset), r, true), paint); }
      else { _canvas.drawRRect(RRect.fromRectAndRadius(rect.deflate(inset), Radius.circular(r)), paint); }
    }
  }

  void _boxOutline(TableReader v, int row, Rect rect, double radius, bool continuous, Uint8List? borderShapeBytes) =>
      _effects.paintBoxOutline(
        _canvas, rect, radius, continuous, _outline,
        v.f32(row, VisualTable.outlineWidth), v.f32(row, VisualTable.outlineOffset),
        v.color(row, VisualTable.outlineColor).packed,
        borderShapeBytes: borderShapeBytes, boxShapes: _boxShapes,
      );

  void _leaf(int index, Rect rect, RRect rrect, double radius, NvTextStyle style) {
    final s = _tree.s;
    if (s.paragraphSlot(index) case final pSlot when pSlot >= 0) {
      _paintParagraph(pSlot, rect, style);
    } else if (s.rowOf(_textTable, index) case final tr when tr >= 0) {
      final text = style.applyTextTransform(s.str(_textTable!, tr, TextTable.text));
      if (text.isNotEmpty && style.fontSize > 0 && (style.color >>> 24) != 0) {
        _layout(text, style, rect.width, style.maxLines).paint(_canvas, rect.topLeft);
      }
    }
    if (_painterDispatch.isActive && !(_suppressedNodes?.contains(s.nodeId(index)) ?? false)) {
      _ctx.textStyle = style;
      final match = _painterDispatch.matchSlot(s, index);
      if (match >= 0) {
        _paintTableSlot(s, index, match, rect, radius);
      } else if (match == NvSlotDispatch.matchMultiple) {
        for (var i = 0; i < _painterDispatch.activeSlotCount; i++) {
          final slot = _painterDispatch.activeSlotAt(i);
          if (s.hasTable(index, slot)) {
            _paintTableSlot(s, index, slot, rect, radius);
          }
        }
      }
    }
    if (_paintingContext case final pc? when _layerDispatch.isActive) {
      _ctx.textStyle = style;
      final match = _layerDispatch.matchSlot(s, index);
      if (match >= 0) {
        _paintLayerSlot(pc, s, index, match, rect, rrect, radius);
      } else if (match == NvSlotDispatch.matchMultiple) {
        for (var i = 0; i < _layerDispatch.activeSlotCount; i++) {
          final slot = _layerDispatch.activeSlotAt(i);
          if (s.hasTable(index, slot)) {
            _paintLayerSlot(pc, s, index, slot, rect, rrect, radius);
          }
        }
      }
    }
  }

  bool _nodeOwnsBoxChrome(SceneReader s, int index) {
    final id = s.nodeId(index);
    if (_chromeOwnedNodes?.contains(id) ?? false) return true;
    if (!_painterDispatch.isActive || (_suppressedNodes?.contains(id) ?? false)) return false;
    final match = _painterDispatch.matchSlot(s, index);
    if (match >= 0) {
      final row = _painterDispatch.rowAtSlot(s, index, match);
      return row >= 0 && _painterDispatch.itemAt(match).ownsBoxChrome(_tree, _painterDispatch.tableAt(match)!, row, index);
    }
    if (match == NvSlotDispatch.matchMultiple) {
      for (var i = 0; i < _painterDispatch.activeSlotCount; i++) {
        final slot = _painterDispatch.activeSlotAt(i);
        if (!s.hasTable(index, slot)) continue;
        final row = _painterDispatch.rowAtSlot(s, index, slot);
        if (row >= 0 && _painterDispatch.itemAt(slot).ownsBoxChrome(_tree, _painterDispatch.tableAt(slot)!, row, index)) return true;
      }
    }
    return false;
  }

  void _paintTableSlot(SceneReader s, int index, int slot, Rect rect, double radius) {
    final row = _painterDispatch.rowAtSlot(s, index, slot);
    if (row >= 0) { _painterDispatch.itemAt(slot).paint(_ctx, _painterDispatch.tableAt(slot)!, row, index, rect, radius); }
  }

  void _paintLayerSlot(PaintingContext pc, SceneReader s, int index, int slot, Rect rect, RRect rrect, double radius) {
    final row = _layerDispatch.rowAtSlot(s, index, slot);
    if (row < 0) { return; }
    final table = _layerDispatch.tableAt(slot)!, lp = _layerDispatch.itemAt(slot);
    void emit(PaintingContext c, Offset _) => _withContext(c, () => lp.paintLayer(c, _ctx, table, row, index, rect, radius));
    radius > 0 ? pc.pushClipRRect(true, Offset.zero, rect, rrect, emit) : pc.pushClipRect(true, Offset.zero, rect, emit);
  }

  void _paintParagraph(int pSlot, Rect rect, NvTextStyle style) {
    final s = _tree.s;
    final span = s.paragraphSpan(pSlot);
    if (span.textLen == 0) {
      return;
    }
    final maxLines = span.maxLines > 0 ? span.maxLines : style.maxLines;
    final align = nvTextAlign(span.textAlign);
    final runs = s.paragraphRuns(pSlot);
    if (runs.isEmpty) {
      final text = s.paragraphText(pSlot);
      if (text.isNotEmpty && style.fontSize > 0 && (style.color >>> 24) != 0) {
        _layout(text, style, rect.width, maxLines, whiteSpace: span.whiteSpace).paint(_canvas, rect.topLeft);
      }
      return;
    }
    final runKeys = <NvRunKey>[];
    for (var k = 0; k < runs.length; k++) {
      final r = runs[k];
      final runText = s.runText(pSlot, r);
      if (runText.isEmpty) {
        continue;
      }
      runKeys.add(nvRunKey(runText, r, s.runFontFamily(r),
          fallbackSize: style.fontSize, fallbackFamily: style.fontFamily,
          variations: nvDecodeFontSettings(r.fontVariations, _resources),
          features: nvDecodeFontSettings(r.fontFeatures, _resources, features: true)));
    }
    if (runKeys.isEmpty) {
      return;
    }
    final dir = span.baseDirection == baseDirRtl ? TextDirection.rtl : TextDirection.ltr;
    // Superscript / subscript runs keep their place in the line and paint moved by their baseline
    // shift: the unshifted runs paint first, then each shifted run alone at its offset.
    for (var layer = -1; layer < runKeys.length; layer++) {
      if (layer >= 0 && runKeys[layer].baselineShift == 0) continue;
      final key = NvParagraphKey(runKeys, align, dir, maxLines, rect.width,
          whiteSpace: span.whiteSpace, layer: layer < 0 ? null : layer);
      _usedParagraphs.add(key);
      final painter = _paragraphs[key] ??= nvParagraphPainter(runKeys,
          align: align, textDirection: dir, maxLines: maxLines, layer: key.layer);
      final dy = layer < 0 ? 0.0 : -runKeys[layer].baselineShift;
      nvLayoutInBox(painter, rect.width, _ctx.devicePixelRatio, whiteSpace: span.whiteSpace)
          .paint(_canvas, rect.topLeft.translate(0, dy));
    }
  }

  TextPainter _layout(String text, NvTextStyle style, double width, int? maxLines,
      {int whiteSpace = NvWhiteSpace.normal}) {
    final key = (text, style, width, maxLines, whiteSpace, style.fontSettingsVersion(_resources));
    _usedText.add(key);
    final painter = _text[key] ??= TextPainter(
      text: TextSpan(text: text, style: style.toTextStyle(resources: _resources)),
      textAlign: style.flutterAlign,
      textDirection: TextDirection.ltr,
      maxLines: maxLines == null || maxLines == 0 ? null : maxLines,
      ellipsis: maxLines == null || maxLines == 0 ? null : '…',
    );
    return nvLayoutInBox(painter, width, _ctx.devicePixelRatio, whiteSpace: whiteSpace);
  }

  /// Forwards OS memory pressure to registered table painters and clears text caches on
  /// [NvMemoryPressureLevel.background] / [NvMemoryPressureLevel.critical].
  void trimMemory(NvMemoryPressureLevel level) {
    if (_disposed) return;
    for (final p in _tablePainters) {
      p.onMemoryPressure(level);
    }
    if (level.code >= NvMemoryPressureLevel.background.code) {
      for (final p in _text.values) { p.dispose(); }
      _text.clear();
      _usedText.clear();
      for (final p in _paragraphs.values) { p.dispose(); }
      _paragraphs.clear();
      _usedParagraphs.clear();
    }
  }

  /// Releases cached text layouts and (when owned) disposes registered table painters.
  void dispose() {
    _disposed = true;
    for (final p in _text.values) { p.dispose(); }
    _text.clear();
    for (final p in _paragraphs.values) { p.dispose(); }
    _paragraphs.clear();
    if (_ownsTablePainters) { for (final p in _tablePainters) { p.dispose(); } }
  }
}
