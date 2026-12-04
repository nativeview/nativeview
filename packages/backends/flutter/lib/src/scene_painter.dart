/// Paints a published `libnve_runtime` scene onto a Flutter [Canvas] straight from its tables:
/// `Visual` (fill, border, radius, opacity, visibility, overflow clip, z-order), `Transform`,
/// inherited `Typography`, `TextContent`, `TextInput`, `Image`, scroll shifts, and module tables
/// dispatched via 128-slot dense [NveTablePainter] / [NveTableLayerPainter] tables.
library;

import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/foundation.dart' show Listenable;
import 'package:flutter/rendering.dart';
import 'package:nve_host/nve_host.dart';

import 'scene_image_cache.dart';
import 'scene_resources.dart';
import 'scene_style.dart';
import 'scene_text_keys.dart';
import 'scene_tree.dart';
import 'table_dispatch.dart';

/// Everything a [NveTablePainter] or [NveTableLayerPainter] may use while painting one node.
final class NvePaintContext {
  NvePaintContext._(this._canvas, this.tree, this.resources, {this.paintingContext, this.defaultFontFamily});

  final Canvas? _canvas;
  final PaintingContext? paintingContext;
  final NveSceneTree tree;
  final NveSceneResources? resources;
  final String? defaultFontFamily;

  Canvas get canvas => paintingContext?.canvas ?? _canvas!;
}

/// Paints the leaf content of nodes carrying a module table (keyed by its `Key64`).
abstract class NveTablePainter {
  Key64 get tableKey;
  Listenable? get repaint => null;
  void paint(NvePaintContext ctx, TableReader table, int row, int index, Rect rect, double radius);
}

/// Paints module-table nodes that emit composited Flutter [Layer]s (such as external GPU
/// `TextureLayer`s) in exact scene Z-order with clips, transforms, opacity, and overlays.
abstract interface class NveTableLayerPainter {
  Key64 get tableKey;
  Listenable? get repaint;
  void paintLayer(PaintingContext context, NvePaintContext ctx, TableReader table, int row, int index, Rect rect, double radius);
}

/// Retained-free scene painter; keeps only a per-paint text layout cache and the image cache.
final class NveScenePainter {
  NveScenePainter({
    NveSceneImageCache? imageCache,
    List<NveTablePainter>? tablePainters,
    List<NveTableLayerPainter>? layerPainters,
  })  : imageCache = imageCache ?? NveSceneImageCache(),
        _tablePainters = List<NveTablePainter>.unmodifiable(tablePainters ?? const <NveTablePainter>[]),
        _layerPainters = List<NveTableLayerPainter>.unmodifiable(layerPainters ?? const <NveTableLayerPainter>[]) {
    _painterDispatch = NveSlotDispatch<NveTablePainter>(_tablePainters, _tablePainterKey);
    _layerDispatch = NveSlotDispatch<NveTableLayerPainter>(_layerPainters, _layerPainterKey);
  }

  static Key64 _tablePainterKey(NveTablePainter p) => p.tableKey;
  static Key64 _layerPainterKey(NveTableLayerPainter p) => p.tableKey;

  static const int _placeholderColor = 0xB4B8A394; // rgba(148, 163, 184, 180)

  /// Reused for every solid fill (overlay scrims from the item's `backdrop_color`, backgrounds,
  /// opacity layers): painting allocates no `Paint` per node or per frame.
  final Paint _fill = Paint();

  final NveSceneImageCache imageCache;
  List<NveTablePainter> _tablePainters;
  List<NveTableLayerPainter> _layerPainters;
  List<NveTablePainter> get tablePainters => _tablePainters;
  List<NveTableLayerPainter> get layerPainters => _layerPainters;
  final Map<NveTextKey, TextPainter> _text = <NveTextKey, TextPainter>{};
  final Set<NveTextKey> _usedText = <NveTextKey>{};
  final Map<NveParagraphKey, TextPainter> _paragraphs = <NveParagraphKey, TextPainter>{};
  final Set<NveParagraphKey> _usedParagraphs = <NveParagraphKey>{};
  bool _disposed = false;

  bool get isDisposed => _disposed;
  bool get hasLayerPainters => _layerPainters.isNotEmpty;

  /// Replaces registered module painters in place while keeping cached text layouts and decoded
  /// images intact. Duplicate `tableKey`s throw [ArgumentError] before mutating state.
  void updatePainters({List<NveTablePainter>? tablePainters, List<NveTableLayerPainter>? layerPainters}) {
    final nextTable = List<NveTablePainter>.unmodifiable(tablePainters ?? const <NveTablePainter>[]);
    final nextLayer = List<NveTableLayerPainter>.unmodifiable(layerPainters ?? const <NveTableLayerPainter>[]);
    final nextPainterDispatch = NveSlotDispatch<NveTablePainter>(nextTable, _tablePainterKey);
    final nextLayerDispatch = NveSlotDispatch<NveTableLayerPainter>(nextLayer, _layerPainterKey);
    _tablePainters = nextTable;
    _layerPainters = nextLayer;
    _painterDispatch = nextPainterDispatch;
    _layerDispatch = nextLayerDispatch;
    _slotsResolved = false;
  }

  /// Visit marks reused by every paint walk (epoch-stamped, no per-paint allocation).
  final NveTreeWalk _walk = NveTreeWalk();

  // Borrowed for one [paint] call only (the tree's reader is valid inside `withScene`).
  Canvas? _rawCanvas;
  PaintingContext? _paintingContext;
  Canvas get _canvas => _paintingContext?.canvas ?? _rawCanvas!;
  late NveSceneTree _tree;
  late Offset _origin;
  late NvePaintContext _ctx;
  bool _painting = false;
  NveSceneResources? _resources;
  String? _defaultFontFamily;
  VoidCallback? _onImage;
  TableReader? _typo, _textTable, _input, _image, _transform;
  late NveSlotDispatch<NveTablePainter> _painterDispatch;
  late NveSlotDispatch<NveTableLayerPainter> _layerDispatch;

  int _typoSlot = -1, _textSlot = -1, _inputSlot = -1, _imageSlot = -1, _transformSlot = -1;
  int _resolvedEpoch = -1;
  int _resolvedLayoutHash = 0;
  bool _slotsResolved = false;

  static String _inlineImageKey(int version) => 'nve-res:$version';

  void _ensureSlots(SceneReader s) {
    if (_slotsResolved && _resolvedEpoch == s.sceneEpoch && _resolvedLayoutHash == s.tableLayoutHash) {
      return;
    }
    _resolvedEpoch = s.sceneEpoch;
    _resolvedLayoutHash = s.tableLayoutHash;
    _slotsResolved = true;

    _typoSlot = s.findTable(TypographyTable.key)?.slot ?? -1;
    _textSlot = s.findTable(TextTable.key)?.slot ?? -1;
    _inputSlot = s.findTable(TextInputTable.key)?.slot ?? -1;
    _imageSlot = s.findTable(ImageTable.key)?.slot ?? -1;
    _transformSlot = s.findTable(TransformTable.key)?.slot ?? -1;
    _painterDispatch.resolve(s);
    _layerDispatch.resolve(s);
  }

  /// Paints [tree] with the surface origin at [origin] onto a raw [Canvas].
  void paint(Canvas canvas, NveSceneTree tree, Offset origin,
          {NveSceneResources? resources, String? defaultFontFamily, VoidCallback? onImageLoaded}) =>
      _runPaint(canvas, null, tree, origin, resources, defaultFontFamily, onImageLoaded);

  /// Paints [tree] with a composited [PaintingContext] so [layerPainters] can emit `Layer`s
  /// (e.g. `TextureLayer`) in exact scene Z-order; falls back to the zero-layer [paint] path when
  /// the frame carries no active layer-painter tables.
  void paintWithContext(PaintingContext context, NveSceneTree tree, Offset origin,
      {NveSceneResources? resources, String? defaultFontFamily, VoidCallback? onImageLoaded}) {
    final s = tree.s;
    _ensureSlots(s);
    final active = _layerDispatch.hasAnyLiveRows(s);
    _runPaint(active ? null : context.canvas, active ? context : null, tree, origin, resources, defaultFontFamily, onImageLoaded);
  }

  static void _pruneCache<K>(Map<K, TextPainter> cache, Set<K> used) => cache.removeWhere((k, p) {
        final stale = !used.contains(k);
        if (stale) {
          p.dispose();
        }
        return stale;
      });

  void _runPaint(Canvas? canvas, PaintingContext? pc, NveSceneTree tree, Offset origin,
      NveSceneResources? resources, String? defaultFontFamily, VoidCallback? onImageLoaded) {
    final root = tree.root;
    if (root < 0 || _painting) {
      return;
    }
    final saveCount = canvas?.getSaveCount();
    _painting = true;
    try {
      final s = tree.s;
      _rawCanvas = canvas; _paintingContext = pc; _tree = tree; _origin = origin;
      _resources = resources; _defaultFontFamily = defaultFontFamily; _onImage = onImageLoaded;
      _ctx = NvePaintContext._(canvas, tree, resources, paintingContext: pc, defaultFontFamily: defaultFontFamily);
      tree.walk(_walk);
      // Inline image keys are the source's content versions (`scene_epoch` + `dirty_resources`):
      // they change exactly when a resource id's bytes do, and superseded decodes are evicted now
      // instead of waiting for LRU pressure.
      resources?.versions.observe(s.sceneEpoch, s.frameId, s.dirtyResources,
          onRetired: (v) => imageCache.evict(_inlineImageKey(v)));
      _ensureSlots(s);
      _typo = _typoSlot >= 0 ? s.tableAtSlot(_typoSlot) : null;
      _textTable = _textSlot >= 0 ? s.tableAtSlot(_textSlot) : null;
      _input = _inputSlot >= 0 ? s.tableAtSlot(_inputSlot) : null;
      _image = _imageSlot >= 0 ? s.tableAtSlot(_imageSlot) : null;
      _transform = _transformSlot >= 0 ? s.tableAtSlot(_transformSlot) : null;
      _painterDispatch.bindFrame(s);
      if (pc != null) {
        _layerDispatch.bindFrame(s);
      }
      _usedText.clear();
      _usedParagraphs.clear();
      final baseStyle = NveTextStyle(fontFamily: defaultFontFamily);
      _node(root, Offset.zero, false, baseStyle);
      final ov = s.overlays;
      for (var k = 0; k < ov.count; k++) {
        if (ov.hasBackdropScrim(k)) {
          _canvas.drawRect(tree.rectOf(root).shift(origin), _fill..color = Color(ov.backdropArgb(k)));
        }
        final ovIdx = s.indexOf(ov.nodeId(k));
        _node(ovIdx, Offset(s.x(ovIdx) - ov.x(k), s.y(ovIdx) - ov.y(k)), false, baseStyle);
      }
      _pruneCache(_text, _usedText);
      _pruneCache(_paragraphs, _usedParagraphs);
    } finally {
      // Balanced canvas even when a malformed scene throws mid-tree; no borrowed reader escapes.
      if (saveCount != null) {
        canvas!.restoreToCount(saveCount);
      }
      _painterDispatch.clearFrame();
      _layerDispatch.clearFrame();
      _rawCanvas = _paintingContext = null; _typo = _textTable = _input = _image = _transform = null;
      _resources = null; _defaultFontFamily = null; _onImage = null; _painting = false;
    }
  }

  void _withContext(PaintingContext c, VoidCallback fn) {
    final prevPc = _paintingContext, prevCtx = _ctx;
    _paintingContext = c;
    _ctx = NvePaintContext._(null, _tree, _resources, paintingContext: c, defaultFontFamily: _defaultFontFamily);
    try {
      fn();
    } finally {
      _paintingContext = prevPc;
      _ctx = prevCtx;
    }
  }

  void _node(int index, Offset shift, bool parentHidden, NveTextStyle inherited) {
    final t = _tree, s = t.s;
    if (!_walk.enter(index) || t.isDisplayNone(index)) {
      return;
    }
    final v = t.visual;
    final vr = s.rowOf(v, index);
    final hidden = vr < 0
        ? parentHidden
        : switch (v!.enumValue(vr, VisualTable.visibility)) {
            NveVisibility.visible => false,
            NveVisibility.hidden => true,
            _ => parentHidden,
          };
    final opacity = vr < 0 ? 1.0 : v!.f32(vr, VisualTable.opacity).clamp(0.0, 1.0);
    if (opacity <= 0.001) {
      return;
    }
    final rect = t.rectOf(index).shift(_origin - shift);
    final tr = s.rowOf(_transform, index);
    final radius = vr < 0 ? 0.0 : math.max(0.0, v!.f32(vr, VisualTable.borderRadius));
    final rrect = RRect.fromRectAndRadius(rect, Radius.circular(radius));
    final style = inherited.resolve(s, _typo, index);

    void paintContent() {
      if (!hidden && rect.width > 0 && rect.height > 0) {
        if (vr >= 0) {
          final bg = v!.color(vr, VisualTable.background).packed;
          if ((bg >>> 24) != 0) {
            _canvas.drawRRect(rrect, _fill..color = nveColor(bg));
          }
        }
        _leaf(index, rect, rrect, radius, style);
        if (vr >= 0) {
          _boxBorder(v!, vr, rect, radius);
        }
      }
      final kids = t.paintOrder(index);
      if (kids.isEmpty) {
        return;
      }
      final childShift = shift + t.scrollShift(index);
      void paintKids() {
        for (final kid in kids) {
          _node(kid, childShift, hidden, style);
        }
      }

      if (!t.clipsChildren(index)) {
        paintKids();
      } else if (_paintingContext case final pc?) {
        pc.pushClipRRect(true, Offset.zero, rect, rrect, (c, _) => _withContext(c, paintKids));
      } else {
        _canvas..save()..clipRRect(rrect);
        paintKids();
        _canvas.restore();
      }
    }

    if (_paintingContext case final pc?) {
      void run(PaintingContext c, Offset _) => tr >= 0
          ? c.pushTransform(true, Offset.zero, Matrix4.fromFloat64List(_matrix(_transform!, tr, rect)),
              (cc, _) => _withContext(cc, paintContent))
          : _withContext(c, paintContent);
      if (opacity < 0.999) {
        pc.pushOpacity(Offset.zero, (opacity * 255).round().clamp(0, 255), run);
      } else {
        run(pc, Offset.zero);
      }
      return;
    }

    var saves = 0;
    if (opacity < 0.999) {
      _canvas.saveLayer(null, _fill..color = Color.fromRGBO(0, 0, 0, opacity));
      saves++;
    }
    if (tr >= 0) {
      _canvas
        ..save()
        ..transform(_matrix(_transform!, tr, rect));
      saves++;
    }
    paintContent();
    for (; saves > 0; saves--) {
      _canvas.restore();
    }
  }

  Float64List _matrix(TableReader tf, int row, Rect rect) {
    final ox = rect.left + rect.width * tf.f32(row, TransformTable.originX);
    final oy = rect.top + rect.height * tf.f32(row, TransformTable.originY);
    final rad = tf.f32(row, TransformTable.rotateDeg) * math.pi / 180;
    final sx = tf.f32(row, TransformTable.scaleX), sy = tf.f32(row, TransformTable.scaleY);
    final c = math.cos(rad), n = math.sin(rad);
    // translate(t + origin) · rotate · scale · translate(-origin), column-major 4×4.
    final tx = tf.f32(row, TransformTable.translateX) + ox, ty = tf.f32(row, TransformTable.translateY) + oy;
    final a = c * sx, b = n * sx, cc = -n * sy, d = c * sy;
    return Float64List.fromList(<double>[
      a, b, 0, 0, //
      cc, d, 0, 0, //
      0, 0, 1, 0, //
      tx - a * ox - cc * oy, ty - b * ox - d * oy, 0, 1,
    ]);
  }

  void _boxBorder(TableReader v, int row, Rect rect, double radius) {
    final bw = v.f32(row, VisualTable.borderWidth), bc = v.color(row, VisualTable.borderColor).packed;
    if (bw > 0 && (bc >>> 24) != 0) {
      final inset = rect.width > bw && rect.height > bw ? bw / 2 : 0.0;
      _canvas.drawRRect(RRect.fromRectAndRadius(rect.deflate(inset), Radius.circular(math.max(0.0, radius - inset))),
          Paint()..style = PaintingStyle.stroke..strokeWidth = bw..color = nveColor(bc));
    }
  }

  void _leaf(int index, Rect rect, RRect rrect, double radius, NveTextStyle style) {
    final s = _tree.s;
    final ir = s.rowOf(_image, index);
    if (ir >= 0) {
      _paintImage(_image!, ir, index, rect, rrect);
    }
    final inputRow = s.rowOf(_input, index);
    if (inputRow >= 0) {
      _paintInput(_input!, inputRow, index, rect, style);
    } else if (s.paragraphSlot(index) case final pSlot when pSlot >= 0) {
      _paintParagraph(pSlot, rect, style);
    } else if (s.rowOf(_textTable, index) case final tr when tr >= 0) {
      final text = s.str(_textTable!, tr, TextTable.text);
      if (text.isNotEmpty && style.fontSize > 0 && (style.color >>> 24) != 0) {
        _layout(text, style, rect.width, style.maxLines).paint(_canvas, rect.topLeft);
      }
    }
    if (_painterDispatch.isActive) {
      final match = _painterDispatch.matchSlot(s, index);
      if (match >= 0) {
        _paintTableSlot(s, index, match, rect, radius);
      } else if (match == NveSlotDispatch.matchMultiple) {
        for (var i = 0; i < _painterDispatch.activeSlotCount; i++) {
          final slot = _painterDispatch.activeSlotAt(i);
          if (s.hasTable(index, slot)) {
            _paintTableSlot(s, index, slot, rect, radius);
          }
        }
      }
    }
    if (_paintingContext case final pc? when _layerDispatch.isActive) {
      final match = _layerDispatch.matchSlot(s, index);
      if (match >= 0) {
        _paintLayerSlot(pc, s, index, match, rect, rrect, radius);
      } else if (match == NveSlotDispatch.matchMultiple) {
        for (var i = 0; i < _layerDispatch.activeSlotCount; i++) {
          final slot = _layerDispatch.activeSlotAt(i);
          if (s.hasTable(index, slot)) {
            _paintLayerSlot(pc, s, index, slot, rect, rrect, radius);
          }
        }
      }
    }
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

  void _paintInput(TableReader t, int row, int index, Rect rect, NveTextStyle style) {
    final s = _tree.s;
    final value = s.str(t, row, TextInputTable.value);
    final secure = t.boolean(row, TextInputTable.secure);
    final multiline = t.boolean(row, TextInputTable.multiline);
    final shown = value.isEmpty ? s.str(t, row, TextInputTable.placeholder) : (secure ? '•' * value.runes.length : value);
    if (shown.isEmpty) {
      return;
    }
    final inner = _inputInnerRect(index, rect, style.fontSize);
    final p = _layout(shown, style, inner.width, multiline ? null : 1,
        colorOverride: value.isEmpty ? _placeholderColor : null);
    _canvas
      ..save()
      ..clipRect(rect)
      ..translate(inner.left, inner.top);
    p.paint(_canvas, Offset.zero);
    _canvas.restore();
  }

  /// Content box of a text input: `Layout` point paddings, else vertically centered (matches the
  /// native backends' `compute_text_input_inner_rect`).
  Rect _inputInnerRect(int index, Rect rect, double fontSize) {
    final layout = _tree.layout;
    final row = _tree.s.rowOf(layout, index);
    double pad(FieldSpec f) {
      if (row < 0) {
        return 0;
      }
      final l = layout!.length(row, f);
      return l.unit == LengthUnit.points ? math.max(0.0, l.value) : 0.0;
    }

    final left = pad(LayoutTable.paddingLeft), right = pad(LayoutTable.paddingRight);
    var top = pad(LayoutTable.paddingTop);
    final bottom = pad(LayoutTable.paddingBottom);
    if (top == 0 && bottom == 0 && rect.height > fontSize * 1.4) {
      top = math.max(0.0, (rect.height - fontSize * 1.35) / 2);
    }
    return Rect.fromLTWH(rect.left + left, rect.top + top, math.max(1.0, rect.width - left - right),
        math.max(1.0, rect.height - top - bottom));
  }

  void _paintImage(TableReader t, int row, int nodeIndex, Rect rect, RRect rrect) {
    final id = t.resource(row, ImageTable.src);
    final payload = _resources?.payload(id, expectedKind: imageSrcResourceKind);
    final img = switch (payload == null ? null : decodeImageSource(payload)) {
      NveImageUrl(:final uri) => imageCache.resolveOrRequest(uri, onDecoded: _onImage),
      NveImageBytes(:final bytes) when bytes.isEmpty => null,
      // The key is the id's content version, so rewritten bytes (even of equal length) decode
      // anew and an old failure never sticks. `decode` runs synchronously inside this call, so
      // the borrowed bytes are copied before the scene read ends.
      NveImageBytes(:final bytes) => imageCache.resolveOrRequest(_inlineImageKey(_resources!.versions.versionOf(id)),
          onDecoded: _onImage, decode: () => NveSceneImageCache.decodeEncodedBytes(Uint8List.fromList(bytes))),
      null => null,
    };
    if (img == null) {
      return;
    }
    final w = img.width.toDouble(), h = img.height.toDouble();
    final f = _tree.s.facts;
    final fx = f.imageDestRectAt(nodeIndex, 0);
    final fy = f.imageDestRectAt(nodeIndex, 1);
    final fw = f.imageDestRectAt(nodeIndex, 2);
    final fh = f.imageDestRectAt(nodeIndex, 3);
    final Rect srcRect;
    final Rect dstRect;
    if (fw > 0.0 && fh > 0.0) {
      srcRect = Rect.fromLTWH(0.0, 0.0, w, h);
      dstRect = Rect.fromLTWH(rect.left + fx, rect.top + fy, fw, fh);
    } else {
      final mode = switch (t.enumValue(row, ImageTable.fit)) {
        NveImageFit.contain => NveImageResizeMode.contain,
        NveImageFit.fill => NveImageResizeMode.stretch,
        NveImageFit.none => NveImageResizeMode.center,
        NveImageFit.scaleDown => w > rect.width || h > rect.height ? NveImageResizeMode.contain : NveImageResizeMode.center,
        _ => NveImageResizeMode.cover,
      };
      final placement = NveImagePlacement.compute(rect, w, h, mode);
      if (placement == null) {
        return;
      }
      srcRect = placement.srcRect;
      dstRect = placement.dstRect;
    }
    final paint = Paint()
      ..filterQuality = FilterQuality.medium
      ..isAntiAlias = true;
    if (t.optColor(row, ImageTable.tint) case final tint?) {
      paint.colorFilter = ColorFilter.mode(nveColor(tint.packed), BlendMode.srcIn);
    }
    _canvas
      ..save()
      ..clipRRect(rrect)
      ..drawImageRect(img, srcRect, dstRect, paint)
      ..restore();
  }

  void _paintParagraph(int pSlot, Rect rect, NveTextStyle style) {
    final s = _tree.s;
    final span = s.paragraphSpan(pSlot);
    if (span.textLen == 0) {
      return;
    }
    final maxLines = span.maxLines > 0 ? span.maxLines : style.maxLines;
    final align = switch (span.textAlign) {
      NveTextAlign.end => TextAlign.end,
      NveTextAlign.left => TextAlign.left,
      NveTextAlign.right => TextAlign.right,
      NveTextAlign.center => TextAlign.center,
      NveTextAlign.justify => TextAlign.justify,
      _ => TextAlign.start,
    };
    final runs = s.paragraphRuns(pSlot);
    if (runs.isEmpty) {
      final text = s.paragraphText(pSlot);
      if (text.isNotEmpty && style.fontSize > 0 && (style.color >>> 24) != 0) {
        _layout(text, style, rect.width, maxLines).paint(_canvas, rect.topLeft);
      }
      return;
    }
    final runKeys = <NveRunKey>[];
    for (var k = 0; k < runs.length; k++) {
      final r = runs[k];
      final runText = s.runText(pSlot, r);
      if (runText.isEmpty) {
        continue;
      }
      final family = s.runFontFamily(r);
      runKeys.add((
        runText, r.color, r.background,
        r.fontSize.isFinite && r.fontSize > 0 ? r.fontSize : style.fontSize,
        r.fontWeight, r.fontStyle != NveFontStyle.normal,
        family.isEmpty ? style.fontFamily : family,
        r.letterSpacing.isFinite ? r.letterSpacing : 0.0,
        r.lineHeight.isFinite ? r.lineHeight : 0.0,
        r.lineHeightUnit, r.textDecoration, (r.runFlags & textRunFlagHidden) != 0,
      ));
    }
    if (runKeys.isEmpty) {
      return;
    }
    final dir = span.baseDirection == baseDirRtl ? TextDirection.rtl : TextDirection.ltr;
    final key = NveParagraphKey(runKeys, align, dir, maxLines, rect.width);
    _usedParagraphs.add(key);
    final painter = _paragraphs[key] ??= TextPainter(
      text: TextSpan(children: [for (final rk in runKeys) rk.toSpan()]),
      textAlign: align,
      textDirection: dir,
      maxLines: maxLines == null || maxLines == 0 ? null : maxLines,
      ellipsis: maxLines == null || maxLines == 0 ? null : '…',
    )..layout(maxWidth: math.max(0.0, rect.width + 0.5));
    painter.paint(_canvas, rect.topLeft);
  }

  TextPainter _layout(String text, NveTextStyle style, double width, int? maxLines, {int? colorOverride}) {
    // Runtime text measurement and Flutter shaping can differ by sub-pixel amounts: half a point of
    // slack keeps a line the runtime measured as fitting from wrapping here.
    final key = (text, style, width, maxLines, colorOverride);
    _usedText.add(key);
    return _text[key] ??= TextPainter(
      text: TextSpan(text: text, style: style.toTextStyle(colorOverride: colorOverride)),
      textAlign: style.flutterAlign,
      textDirection: TextDirection.ltr,
      maxLines: maxLines == null || maxLines == 0 ? null : maxLines,
      ellipsis: maxLines == null || maxLines == 0 ? null : '…',
    )..layout(maxWidth: math.max(0.0, width + 0.5));
  }

  /// Releases cached text layouts and decoded images.
  void dispose() {
    _disposed = true;
    for (final p in _text.values) {
      p.dispose();
    }
    _text.clear();
    for (final p in _paragraphs.values) {
      p.dispose();
    }
    _paragraphs.clear();
    imageCache.dispose();
  }
}
