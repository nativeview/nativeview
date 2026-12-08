/// Builds an in-memory [NvSceneTree] carrying `nv.blur_surface` ([BlurSurfaceTable]) and renders
/// it through [NvScenePainter] + [NvBlurTableLayerPainter] inside a Flutter [LeafRenderObjectWidget].
library;

import 'dart:convert';
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:nativeview_blur_flutter/nativeview_blur_flutter.dart';
import 'package:nativeview_flutter/web.dart';

import 'state.dart';

final class _TableSpec {
  const _TableSpec(this.key, this.words, this.sparse, this.defaults);

  final Key64 key;
  final int words;
  final bool sparse;
  final List<int> defaults;
}

final _visualSpec = _TableSpec(
  VisualTable.key,
  VisualTable.words,
  !VisualTable.dense,
  VisualTable.defaults,
);
final _textSpec = _TableSpec(
  TextTable.key,
  TextTable.words,
  !TextTable.dense,
  TextTable.defaults,
);
final _typoSpec = _TableSpec(
  TypographyTable.key,
  TypographyTable.words,
  !TypographyTable.dense,
  TypographyTable.defaults,
);
final _blurSpec = _TableSpec(
  BlurSurfaceTable.key,
  BlurSurfaceTable.words,
  !BlurSurfaceTable.dense,
  BlurSurfaceTable.defaults,
);

final class _TableBuffer {
  _TableBuffer(this.spec, this.slot);

  final _TableSpec spec;
  final int slot;
  final Map<int, Uint32List> rows = <int, Uint32List>{};
}

final class _MiniSceneBuilder {
  static const Key64 _schema = Key64(0x1234, 0x5678);

  final List<Rect> _rects = <Rect>[Rect.zero];
  final List<int> _parents = <int>[0];
  final List<List<int>> _children = <List<int>>[<int>[]];
  final Map<Key64, _TableBuffer> _tables = <Key64, _TableBuffer>{};
  final Map<int, int> _primarySlots = <int, int>{};
  final BytesBuilder _text = BytesBuilder();

  int addNode(Rect rect, {int parent = 0}) {
    final index = _rects.length;
    _rects.add(rect);
    _parents.add(parent);
    _children.add(<int>[]);
    if (parent != 0) {
      _children[parent].add(index);
    }
    return index;
  }

  Uint32List _row(_TableSpec spec, int index, {bool primary = false}) {
    final table = _tables.putIfAbsent(
      spec.key,
      () => _TableBuffer(spec, _tables.length),
    );
    if (primary) {
      _primarySlots[index] = table.slot;
    }
    return table.rows.putIfAbsent(index, () => Uint32List.fromList(spec.defaults));
  }

  void bits(_TableSpec spec, int index, FieldSpec f, int value, {bool primary = false}) {
    final row = _row(spec, index, primary: primary);
    final mask = f.bits >= 32 ? 0xFFFFFFFF : ((1 << f.bits) - 1) << f.shift;
    row[f.word] = (row[f.word] & ~mask & 0xFFFFFFFF) | ((value << f.shift) & mask);
  }

  void optBits(_TableSpec spec, int index, FieldSpec f, int? value) {
    switch (f.opt) {
      case OptEncoding.required:
      case OptEncoding.zeroNiche:
        bits(spec, index, f, value ?? 0);
      case OptEncoding.bit0Present:
        bits(spec, index, f, value == null ? 0 : ((value << 1) | 1));
      case OptEncoding.plusOne:
        bits(spec, index, f, value == null ? 0 : value + 1);
      case OptEncoding.wideBit:
        if (value == null) {
          bits(spec, index, f, 0);
        } else {
          bits(spec, index, f, 1);
          _row(spec, index)[f.valWord] = value & 0xFFFFFFFF;
        }
      case OptEncoding.tagXor:
        throw UnsupportedError('tagXor fields are not used in blur showcase');
    }
  }

  void f32(_TableSpec spec, int index, FieldSpec f, double value, {bool primary = false}) {
    final bd = ByteData(4)..setFloat32(0, value, Endian.little);
    bits(spec, index, f, bd.getUint32(0, Endian.little), primary: primary);
  }

  void str(_TableSpec spec, int index, FieldSpec f, String value) {
    final bytes = utf8.encode(value);
    final row = _row(spec, index);
    row[f.word] = _text.length;
    row[f.word + 1] = bytes.length;
    _text.add(bytes);
  }

  void explicit(_TableSpec spec, int index, Iterable<FieldSpec> fields) {
    var mask = 0;
    for (final f in fields) {
      mask |= 1 << f.explicitBit;
    }
    _row(spec, index)[0] = mask & 0xFFFFFFFF;
  }

  NvSceneTree build({int frameId = 1}) {
    final cap = _rects.length;
    final rows = Uint32List(cap * nodeRowWords);
    final rects = Float32List(cap * layoutRectFloats);
    final kids = <int>[];
    for (var i = 1; i < cap; i++) {
      final b = i * nodeRowWords;
      rows[b + 4] = _parents[i];
      rows[b + 5] = kids.length;
      rows[b + 6] = _children[i].length;
      final primary = _primarySlots[i] ?? primarySlotNone;
      rows[b + 7] = ((primary & 0xFF) << 8) | (1 << 24);
      kids.addAll(_children[i]);
      final r = _rects[i];
      rects.setAll(i * layoutRectFloats, <double>[r.left, r.top, r.width, r.height]);
    }
    final tables = <TableReader>[];
    for (final t in _tables.values) {
      final spec = t.spec;
      for (final i in t.rows.keys) {
        rows[i * nodeRowWords + (t.slot >>> 5)] |= 1 << (t.slot & 31);
      }
      final owners = spec.sparse ? (t.rows.keys.toList()..sort()) : null;
      final count = owners?.length ?? cap;
      final words = Uint32List(count * spec.words);
      for (var r = 0; r < count; r++) {
        final idx = owners?[r] ?? r;
        words.setAll(r * spec.words, t.rows[idx] ?? spec.defaults);
      }
      tables.add(
        owners == null
            ? TableReader(
                key: spec.key,
                slot: t.slot,
                words: spec.words,
                rowCount: count,
                rows: ByteData.sublistView(words),
              )
            : TableReader.sparse(
                key: spec.key,
                slot: t.slot,
                words: spec.words,
                rows: ByteData.sublistView(words),
                owners: owners,
              ),
      );
    }
    return NvSceneTree(
      SceneReader(
        expectedSchema: _schema,
        schemaHash: _schema,
        frameId: Key64(frameId, 0),
        sceneEpoch: 1,
        dirtyResources: Uint32List(0),
        nodeCapacity: cap,
        rows: rows,
        rects: rects,
        textSlab: _text.toBytes(),
        childrenSlab: Uint32List.fromList(kids),
        dirtyIndices: Uint32List(0),
        removedIds: Uint32List(0),
        tables: tables,
        scrollOffsets: Uint32List(0),
        facts: sceneFactEntries(
          topLayerStates: Uint8List(cap),
          boxKinds: Uint8List(cap),
          layoutDirection: Uint8List(cap),
          closeTarget: 0,
          topmostModal: 0,
        ),
      ),
    );
  }
}

/// Builds a live [NvSceneTree] containing the vibrant geometric backdrop, a centered `nv.blur_surface`
/// card driven by [config], and crisp foreground typography nodes above it.
NvSceneTree buildShowcaseSceneTree(
  BlurShowcaseConfig config,
  Size stageSize, {
  int frameId = 1,
}) {
  final width = math.max(240.0, stageSize.width);
  final height = math.max(180.0, stageSize.height);
  final sx = width / ShowcaseBackdrop.referenceWidth;
  final sy = height / ShowcaseBackdrop.referenceHeight;

  final b = _MiniSceneBuilder();
  final root = b.addNode(Rect.fromLTWH(0, 0, width, height));
  b
    ..bits(_visualSpec, root, VisualTable.background, ShowcaseBackdrop.stageBackground)
    ..bits(_visualSpec, root, VisualTable.overflowX, NvOverflow.hidden)
    ..bits(_visualSpec, root, VisualTable.overflowY, NvOverflow.hidden);

  for (final shape in ShowcaseBackdrop.shapes) {
    final scaled = Rect.fromLTWH(
      shape.rect.left * sx,
      shape.rect.top * sy,
      shape.rect.width * sx,
      shape.rect.height * sy,
    );
    final node = b.addNode(scaled, parent: root);
    b
      ..bits(_visualSpec, node, VisualTable.background, shape.packedColor)
      ..f32(_visualSpec, node, VisualTable.borderRadius, shape.radius * math.min(sx, sy));
  }

  final cardW = math.min(math.max(220.0, width * 0.64), 420.0);
  final cardH = math.min(math.max(124.0, height * 0.72), 180.0);
  final cardRect = Rect.fromLTWH(
    (width - cardW) * 0.5,
    (height - cardH) * 0.5,
    cardW,
    cardH,
  );
  final clampedRadius = config.cornerRadius
      .clamp(0.0, math.min(cardW, cardH) * 0.5)
      .toDouble();

  final blurNode = b.addNode(cardRect, parent: root);
  b
    ..f32(_visualSpec, blurNode, VisualTable.borderRadius, clampedRadius)
    ..bits(_visualSpec, blurNode, VisualTable.cornerCurve, config.cornerCurve.wireValue)
    ..f32(_visualSpec, blurNode, VisualTable.borderWidth, 1.25)
    ..bits(_visualSpec, blurNode, VisualTable.borderColor, packRgba(255, 255, 255, 115))
    ..bits(_blurSpec, blurNode, BlurSurfaceTable.material, config.material.wireValue, primary: true)
    ..f32(_blurSpec, blurNode, BlurSurfaceTable.intensity, config.clampedIntensity, primary: true);

  final tintRgba = config.tint.packedRgba;
  if (tintRgba != null) {
    b.optBits(_blurSpec, blurNode, BlurSurfaceTable.tint, tintRgba);
  }

  final pct = (config.clampedIntensity * 100.0).round();
  final sigmaStr = config.effectiveSigma.toStringAsFixed(1);
  _addText(
    b,
    parent: blurNode,
    rect: Rect.fromLTWH(cardRect.left + 20, cardRect.top + 20, cardW - 40, 28),
    text: '${config.material.label} Material',
    fontSize: 18.0,
    fontWeight: 600,
    color: packRgba(248, 250, 252),
  );
  _addText(
    b,
    parent: blurNode,
    rect: Rect.fromLTWH(cardRect.left + 20, cardRect.top + 56, cardW - 40, 38),
    text: 'Sigma ${sigmaStr}px · Intensity $pct% · Tint: ${config.tint.label} · ${config.cornerCurve.label}',
    fontSize: 12.5,
    fontWeight: 500,
    color: packRgba(226, 232, 240, 240),
  );
  _addText(
    b,
    parent: blurNode,
    rect: Rect.fromLTWH(cardRect.left + 20, cardRect.top + 102, cardW - 40, 34),
    text: 'Rendered via NvScenePainter + NvBlurTableLayerPainter (BackdropFilterLayer).',
    fontSize: 12.0,
    fontWeight: 400,
    color: packRgba(241, 245, 249, 225),
  );

  return b.build(frameId: frameId);
}

void _addText(
  _MiniSceneBuilder b, {
  required int parent,
  required Rect rect,
  required String text,
  required double fontSize,
  required int fontWeight,
  required int color,
}) {
  final node = b.addNode(rect, parent: parent);
  b
    ..str(_textSpec, node, TextTable.text, text)
    ..f32(_typoSpec, node, TypographyTable.fontSize, fontSize)
    ..bits(_typoSpec, node, TypographyTable.fontWeight, fontWeight)
    ..bits(_typoSpec, node, TypographyTable.color, color)
    ..explicit(_typoSpec, node, <FieldSpec>[
      TypographyTable.fontSize,
      TypographyTable.fontWeight,
      TypographyTable.color,
    ]);
}

/// Custom clipper using NativeView's [nvBoxPath] so Flutter `BackdropFilter` widgets render exact
/// `Circular` vs `Continuous` squircle corners.
final class BoxCurveClipper extends CustomClipper<Path> {
  const BoxCurveClipper({required this.radius, required this.continuous});

  final double radius;
  final bool continuous;

  @override
  Path getClip(Size size) =>
      nvBoxPath(Offset.zero & size, radius, continuous);

  @override
  bool shouldReclip(BoxCurveClipper oldClipper) =>
      radius != oldClipper.radius || continuous != oldClipper.continuous;
}

/// Foreground border painter stroking NativeView's [nvBoxPath] so selection borders match the
/// exact `Circular` vs `Continuous` corner curve of [BoxCurveClipper].
final class BoxCurveBorderPainter extends CustomPainter {
  const BoxCurveBorderPainter({
    required this.radius,
    required this.continuous,
    required this.color,
    required this.strokeWidth,
  });

  final double radius;
  final bool continuous;
  final Color color;
  final double strokeWidth;

  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty || strokeWidth <= 0) {
      return;
    }
    final inset = strokeWidth * 0.5;
    final rect = (Offset.zero & size).deflate(inset);
    if (rect.isEmpty) {
      return;
    }
    final innerRadius = math.max(0.0, radius - inset);
    final paint = Paint()
      ..style = PaintingStyle.stroke
      ..color = color
      ..strokeWidth = strokeWidth
      ..isAntiAlias = true;
    canvas.drawPath(nvBoxPath(rect, innerRadius, continuous), paint);
  }

  @override
  bool shouldRepaint(BoxCurveBorderPainter oldDelegate) =>
      radius != oldDelegate.radius ||
      continuous != oldDelegate.continuous ||
      color != oldDelegate.color ||
      strokeWidth != oldDelegate.strokeWidth;
}

/// Live composited stage widget painting [NvBlurTableLayerPainter] via [NvScenePainter].
final class NvBlurSceneStage extends LeafRenderObjectWidget {
  const NvBlurSceneStage({
    super.key,
    required this.config,
  });

  final BlurShowcaseConfig config;

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderBlurSceneStage(config);

  @override
  void updateRenderObject(BuildContext context, covariant _RenderBlurSceneStage renderObject) {
    renderObject.config = config;
  }
}

final class _RenderBlurSceneStage extends RenderBox {
  _RenderBlurSceneStage(this._config);

  BlurShowcaseConfig _config;
  int _frameId = 0;
  NvSceneTree? _cachedTree;
  BlurShowcaseConfig? _cachedConfig;
  Size? _cachedSize;
  final NvScenePainter _painter = NvScenePainter(
    layerPainters: <NvTableLayerPainter>[NvBlurTableLayerPainter()],
  );

  BlurShowcaseConfig get config => _config;
  set config(BlurShowcaseConfig value) {
    if (_config == value) {
      return;
    }
    _config = value;
    _cachedTree = null;
    markNeedsPaint();
  }

  @override
  bool get alwaysNeedsCompositing => true;

  @override
  void performLayout() {
    final nextSize = constraints.constrain(
      const Size(ShowcaseBackdrop.referenceWidth, ShowcaseBackdrop.referenceHeight),
    );
    if (nextSize != _cachedSize) {
      _cachedTree = null;
    }
    size = nextSize;
  }

  @override
  void paint(PaintingContext context, Offset offset) {
    if (size.isEmpty) {
      return;
    }
    var tree = _cachedTree;
    if (tree == null || _cachedConfig != _config || _cachedSize != size) {
      _frameId++;
      tree = buildShowcaseSceneTree(_config, size, frameId: _frameId);
      _cachedTree = tree;
      _cachedConfig = _config;
      _cachedSize = size;
    }
    _painter.paintWithContext(context, tree, offset);
  }

  @override
  void dispose() {
    _painter.dispose();
    super.dispose();
  }
}
