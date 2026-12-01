/// Paints a published `libnve_runtime` scene onto a Flutter [Canvas] straight from its tables:
/// `Visual` (fill, border, radius, opacity, visibility, overflow clip, z-order), `Transform`,
/// inherited `Typography`, `TextContent`, `TextInput`, `Image`, scroll shifts, and module tables
/// through [NveTablePainter]s (the canvas draw list ships built in).
library;

import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/painting.dart';
import 'package:nve_host/nve_host.dart';

import 'draw_list_painter.dart';
import 'svg_picture_painter.dart';
import 'scene_image_cache.dart';
import 'scene_resources.dart';
import 'scene_style.dart';
import 'scene_tree.dart';

/// Everything a [NveTablePainter] may use while painting one node.
final class NvePaintContext {
  NvePaintContext._(this.canvas, this.tree, this.resources);

  final Canvas canvas;
  final NveSceneTree tree;
  final NveSceneResources? resources;
}

/// Paints the leaf content of nodes carrying a module table (keyed by its `Key64`).
abstract interface class NveTablePainter {
  Key64 get tableKey;
  void paint(NvePaintContext ctx, TableReader table, int row, int index, Rect rect, double radius);
}

/// `nve.canvas` (`packages/modules/canvas`): `draw_list: Res<DrawList>` (flat `nve.res.draw_list` `u32`-word payload).
final class NveCanvasTablePainter implements NveTablePainter {
  NveCanvasTablePainter([NveDrawListPainter? painter]) : _painter = painter ?? NveDrawListPainter();

  static final Key64 key = constId('nve.canvas');
  static final FieldSpec drawList = FieldSpec(0, FieldKind.resource);

  final NveDrawListPainter _painter;

  @override
  Key64 get tableKey => key;

  @override
  void paint(NvePaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    final bytes = ctx.resources?.payload(table.resource(row, drawList), expectedKind: drawListResourceKind);
    if (bytes != null && bytes.isNotEmpty) {
      _painter.paint(ctx.canvas, rect, bytes, borderRadius: radius);
    }
  }
}

/// `nve.svg` (`packages/modules/svg`): `picture: Res<SvgPicture>` (flat `nve.res.svg_picture`) and
/// `tint: Option<Rgba>`, painted through `dart:ui` paths by [NveSvgPicturePainter].
final class NveSvgTablePainter implements NveTablePainter {
  NveSvgTablePainter([NveSvgPicturePainter? painter]) : _painter = painter ?? NveSvgPicturePainter();

  static final Key64 key = constId('nve.svg');
  static final FieldSpec picture = FieldSpec(0, FieldKind.resource);
  static final FieldSpec tint = FieldSpec(1, FieldKind.color, bits: 1, opt: OptEncoding.wideBit, valWord: 2);

  final NveSvgPicturePainter _painter;

  @override
  Key64 get tableKey => key;

  @override
  void paint(NvePaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    final bytes = ctx.resources?.payload(table.resource(row, picture), expectedKind: svgPictureResourceKind);
    if (bytes != null && bytes.isNotEmpty) {
      _painter.paint(ctx.canvas, rect, bytes, tint: table.optColor(row, tint)?.packed);
    }
  }
}

/// Retained-free scene painter; keeps only a per-paint text layout cache and the image cache.
final class NveScenePainter {
  NveScenePainter({NveSceneImageCache? imageCache, List<NveTablePainter>? tablePainters})
      : imageCache = imageCache ?? NveSceneImageCache(),
        tablePainters = tablePainters ?? <NveTablePainter>[NveCanvasTablePainter(), NveSvgTablePainter()];

  static const int _placeholderColor = 0xB4B8A394; // rgba(148, 163, 184, 180)

  /// Reused for every solid fill (overlay scrims from the item's `backdrop_color`, backgrounds,
  /// opacity layers): painting allocates no `Paint` per node or per frame.
  final Paint _fill = Paint();

  final NveSceneImageCache imageCache;
  final List<NveTablePainter> tablePainters;
  final Map<_TextKey, TextPainter> _text = <_TextKey, TextPainter>{};
  final Set<_TextKey> _usedText = <_TextKey>{};
  final Map<_ParagraphKey, TextPainter> _paragraphs = <_ParagraphKey, TextPainter>{};
  final Set<_ParagraphKey> _usedParagraphs = <_ParagraphKey>{};

  /// Visit marks reused by every paint walk (epoch-stamped, no per-paint allocation).
  final NveTreeWalk _walk = NveTreeWalk();

  // Borrowed for one [paint] call only (the tree's reader is valid inside `withScene`).
  late Canvas _canvas;
  late NveSceneTree _tree;
  late Offset _origin;
  late NvePaintContext _ctx;
  bool _painting = false;
  NveSceneResources? _resources;
  VoidCallback? _onImage;
  TableReader? _typo, _textTable, _input, _image, _transform;
  final List<(NveTablePainter, TableReader)> _modules = <(NveTablePainter, TableReader)>[];

  static String _inlineImageKey(int version) => 'nve-res:$version';

  /// Paints [tree] with the surface origin at [origin].
  void paint(Canvas canvas, NveSceneTree tree, Offset origin,
      {NveSceneResources? resources, String? defaultFontFamily, VoidCallback? onImageLoaded}) {
    final root = tree.root;
    if (root < 0 || _painting) {
      return;
    }
    final saveCount = canvas.getSaveCount();
    _painting = true;
    try {
      _paintScene(canvas, tree, root, origin, resources, defaultFontFamily, onImageLoaded);
    } finally {
      // Balanced canvas even when a malformed scene throws mid-tree; no borrowed reader escapes.
      canvas.restoreToCount(saveCount);
      _modules.clear();
      _typo = _textTable = _input = _image = _transform = null;
      _resources = null;
      _onImage = null;
      _painting = false;
    }
  }

  void _paintScene(Canvas canvas, NveSceneTree tree, int root, Offset origin, NveSceneResources? resources,
      String? defaultFontFamily, VoidCallback? onImageLoaded) {
    final s = tree.s;
    _canvas = canvas;
    _tree = tree;
    _origin = origin;
    _resources = resources;
    _onImage = onImageLoaded;
    _ctx = NvePaintContext._(canvas, tree, resources);
    tree.walk(_walk);
    // Inline image keys are the source's content versions (`scene_epoch` + `dirty_resources`):
    // they change exactly when a resource id's bytes do, and superseded decodes are evicted now
    // instead of waiting for LRU pressure.
    resources?.versions.observe(s.sceneEpoch, s.frameId, s.dirtyResources,
        onRetired: (v) => imageCache.evict(_inlineImageKey(v)));
    _typo = s.findTable(TypographyTable.key);
    _textTable = s.findTable(TextTable.key);
    _input = s.findTable(TextInputTable.key);
    _image = s.findTable(ImageTable.key);
    _transform = s.findTable(TransformTable.key);
    _modules
      ..clear()
      ..addAll([
        for (final p in tablePainters)
          if (s.findTable(p.tableKey) case final t?) (p, t)
      ]);
    _usedText.clear();
    _usedParagraphs.clear();
    final baseStyle = NveTextStyle(fontFamily: defaultFontFamily);
    _node(root, Offset.zero, false, baseStyle);
    final ov = s.overlays;
    for (var k = 0; k < ov.count; k++) {
      if (ov.hasBackdropScrim(k)) {
        canvas.drawRect(tree.rectOf(root).shift(origin), _fill..color = Color(ov.backdropArgb(k)));
      }
      final ovIdx = s.indexOf(ov.nodeId(k));
      _node(ovIdx, Offset(s.x(ovIdx) - ov.x(k), s.y(ovIdx) - ov.y(k)), false, baseStyle);
    }
    _text.removeWhere((k, p) {
      final stale = !_usedText.contains(k);
      if (stale) {
        p.dispose();
      }
      return stale;
    });
    _paragraphs.removeWhere((k, p) {
      final stale = !_usedParagraphs.contains(k);
      if (stale) {
        p.dispose();
      }
      return stale;
    });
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
    var saves = 0;
    if (opacity < 0.999) {
      _canvas.saveLayer(null, _fill..color = Color.fromRGBO(0, 0, 0, opacity));
      saves++;
    }
    final tr = s.rowOf(_transform, index);
    if (tr >= 0) {
      _canvas
        ..save()
        ..transform(_matrix(_transform!, tr, rect));
      saves++;
    }
    final radius = vr < 0 ? 0.0 : math.max(0.0, v!.f32(vr, VisualTable.borderRadius));
    final rrect = RRect.fromRectAndRadius(rect, Radius.circular(radius));
    final style = inherited.resolve(s, _typo, index);
    if (!hidden && rect.width > 0 && rect.height > 0) {
      if (vr >= 0) {
        _box(v!, vr, rect, rrect, radius);
      }
      _leaf(index, rect, rrect, radius, style);
    }
    final kids = t.paintOrder(index);
    if (kids.isNotEmpty) {
      final clip = t.clipsChildren(index);
      if (clip) {
        _canvas
          ..save()
          ..clipRRect(rrect);
      }
      final childShift = shift + t.scrollShift(index);
      for (final kid in kids) {
        _node(kid, childShift, hidden, style);
      }
      if (clip) {
        _canvas.restore();
      }
    }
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

  void _box(TableReader v, int row, Rect rect, RRect rrect, double radius) {
    final bg = v.color(row, VisualTable.background).packed;
    if ((bg >>> 24) != 0) {
      _canvas.drawRRect(rrect, _fill..color = nveColor(bg));
    }
    final bw = v.f32(row, VisualTable.borderWidth);
    final bc = v.color(row, VisualTable.borderColor).packed;
    if (bw > 0 && (bc >>> 24) != 0) {
      final inset = rect.width > bw && rect.height > bw ? bw / 2 : 0.0;
      _canvas.drawRRect(
        RRect.fromRectAndRadius(rect.deflate(inset), Radius.circular(math.max(0.0, radius - inset))),
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = bw
          ..color = nveColor(bc),
      );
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
    for (final (painter, table) in _modules) {
      final row = s.rowOf(table, index);
      if (row >= 0) {
        painter.paint(_ctx, table, row, index, rect, radius);
      }
    }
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
    final runKeys = <_RunKey>[];
    for (var k = 0; k < runs.length; k++) {
      final r = runs[k];
      final runText = s.runText(pSlot, r);
      if (runText.isEmpty) {
        continue;
      }
      final family = s.runFontFamily(r);
      runKeys.add(_RunKey(
        runText,
        r.color,
        r.background,
        r.fontSize.isFinite && r.fontSize > 0 ? r.fontSize : style.fontSize,
        r.fontWeight,
        r.fontStyle != NveFontStyle.normal,
        family.isEmpty ? style.fontFamily : family,
        r.letterSpacing.isFinite ? r.letterSpacing : 0.0,
        r.lineHeight.isFinite ? r.lineHeight : 0.0,
        r.lineHeightUnit,
        r.textDecoration,
        (r.runFlags & textRunFlagHidden) != 0,
      ));
    }
    if (runKeys.isEmpty) {
      return;
    }
    final dir = span.baseDirection == baseDirRtl ? TextDirection.rtl : TextDirection.ltr;
    final key = _ParagraphKey(runKeys, align, dir, maxLines, rect.width);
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
    final key = _TextKey(text, style, width, maxLines, colorOverride);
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

final class _RunKey {
  const _RunKey(
    this.text,
    this.color,
    this.background,
    this.fontSize,
    this.fontWeight,
    this.italic,
    this.fontFamily,
    this.letterSpacing,
    this.lineHeight,
    this.lineHeightUnit,
    this.decoration,
    this.hidden,
  );

  final String text;
  final int color;
  final int background;
  final double fontSize;
  final int fontWeight;
  final bool italic;
  final String? fontFamily;
  final double letterSpacing;
  final double lineHeight;
  final int lineHeightUnit;
  final int decoration;
  final bool hidden;

  TextSpan toSpan() {
    final lhPts = switch (lineHeightUnit) {
      lineHeightPoints when lineHeight > 0 => lineHeight,
      lineHeightPercent when lineHeight > 0 => fontSize * lineHeight / 100.0,
      _ => null,
    };
    return TextSpan(
      text: text,
      style: TextStyle(
        color: hidden ? const Color(0x00000000) : nveColor(color),
        backgroundColor: !hidden && (background >>> 24) != 0 ? nveColor(background) : null,
        fontSize: fontSize,
        fontWeight: FontWeight.values[((fontWeight.clamp(100, 900) + 50) ~/ 100) - 1],
        fontStyle: italic ? FontStyle.italic : FontStyle.normal,
        fontFamily: fontFamily,
        letterSpacing: letterSpacing != 0.0 ? letterSpacing : null,
        height: lhPts != null && fontSize > 0 ? lhPts / fontSize : null,
        decoration: TextDecoration.combine([
          if (decoration & NveTextDecoration.underline != 0) TextDecoration.underline,
          if (decoration & NveTextDecoration.overline != 0) TextDecoration.overline,
          if (decoration & NveTextDecoration.lineThrough != 0) TextDecoration.lineThrough,
        ]),
      ),
    );
  }

  @override
  bool operator ==(Object other) =>
      other is _RunKey &&
      other.text == text &&
      other.color == color &&
      other.background == background &&
      other.fontSize == fontSize &&
      other.fontWeight == fontWeight &&
      other.italic == italic &&
      other.fontFamily == fontFamily &&
      other.letterSpacing == letterSpacing &&
      other.lineHeight == lineHeight &&
      other.lineHeightUnit == lineHeightUnit &&
      other.decoration == decoration &&
      other.hidden == hidden;

  @override
  int get hashCode => Object.hash(text, color, background, fontSize, fontWeight, italic, fontFamily, letterSpacing,
      lineHeight, lineHeightUnit, decoration, hidden);
}

final class _ParagraphKey {
  _ParagraphKey(this.runs, this.align, this.textDirection, this.maxLines, this.width);

  final List<_RunKey> runs;
  final TextAlign align;
  final TextDirection textDirection;
  final int? maxLines;
  final double width;

  @override
  bool operator ==(Object other) {
    if (other is! _ParagraphKey ||
        other.align != align ||
        other.textDirection != textDirection ||
        other.maxLines != maxLines ||
        other.width != width ||
        other.runs.length != runs.length) {
      return false;
    }
    for (var i = 0; i < runs.length; i++) {
      if (other.runs[i] != runs[i]) return false;
    }
    return true;
  }

  @override
  int get hashCode => Object.hash(Object.hashAll(runs), align, textDirection, maxLines, width);
}

final class _TextKey {
  _TextKey(this.text, this.style, this.width, this.maxLines, this.color);

  final String text;
  final NveTextStyle style;
  final double width;
  final int? maxLines;
  final int? color;

  @override
  bool operator ==(Object other) =>
      other is _TextKey &&
      other.text == text &&
      other.width == width &&
      other.maxLines == maxLines &&
      other.color == color &&
      other.style == style;

  @override
  int get hashCode => Object.hash(text, width, maxLines, color, style);
}
