/// Builds an in-memory web-safe [NvSceneTree] carrying `nv.date_text` ([DateTextTable]) + ancestor
/// [TypographyTable] inheritance and renders it through [NvScenePainter] +
/// [NvDateTextTablePainter] inside a Flutter [LeafRenderObjectWidget].
library;

import 'dart:convert';
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import 'package:nativeview_date_text_flutter/nativeview_date_text_flutter.dart';
import 'package:nativeview_flutter/web.dart';

import 'state.dart';

int _rgba(int r, int g, int b, [int a = 0xFF]) =>
    (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);

/// Constructed scene frame for one rendered `nv.date_text` showcase frame.
final class DateTextSceneFrame {
  const DateTextSceneFrame({
    required this.tree,
    required this.textRect,
  });

  final NvSceneTree tree;
  final Rect textRect;
}

/// Builds a live [NvSceneTree] carrying `nv.date_text` ([DateTextTable]) and ancestor
/// [TypographyTable] for [config] and [stageSize].
DateTextSceneFrame buildDateTextSceneFrame(
  DateTextShowcaseConfig config,
  Size stageSize, {
  int frameId = 1,
  double cornerRadius = 12.0,
  DateTextModeOption? modeOverride,
  double fontSize = 36.0,
  int? textColorRgba,
  int textAlign = NvTextAlign.center,
}) {
  const schema = Key64(0x1234, 0x5678);
  final width = math.max(
    1.0,
    (stageSize.width.isFinite && stageSize.width > 0)
        ? stageSize.width
        : DateTextShowcaseConfig.defaultStageSize.width,
  );
  final height = math.max(
    1.0,
    (stageSize.height.isFinite && stageSize.height > 0)
        ? stageSize.height
        : DateTextShowcaseConfig.defaultStageSize.height,
  );

  final padX = math.min(16.0, width * 0.06);
  final padY = math.min(10.0, height * 0.12);
  final textRect = Rect.fromLTWH(
    padX,
    padY,
    math.max(1.0, width - padX * 2.0),
    math.max(1.0, height - padY * 2.0),
  );

  // Nodes: 0 = null sentinel, 1 = root (Visual + Typography), 2 = DateText node.
  const cap = 3;
  final rows = Uint32List(cap * nodeRowWords);
  final rects = Float32List(cap * layoutRectFloats);

  // Slot 0 = Visual, Slot 1 = Typography, Slot 2 = DateText.
  rows[1 * nodeRowWords + 0] = (1 << 0) | (1 << 1);
  rows[1 * nodeRowWords + 4] = 0;
  rows[1 * nodeRowWords + 5] = 0;
  rows[1 * nodeRowWords + 6] = 1;
  rows[1 * nodeRowWords + 7] = ((primarySlotNone & 0xFF) << 8) | (1 << 24);
  rects.setAll(1 * layoutRectFloats, <double>[0.0, 0.0, width, height]);

  // DateText node (index 2), parent 1, DateText primary slot 2.
  rows[2 * nodeRowWords + 0] = 1 << 2;
  rows[2 * nodeRowWords + 4] = 1;
  rows[2 * nodeRowWords + 5] = 1;
  rows[2 * nodeRowWords + 6] = 0;
  rows[2 * nodeRowWords + 7] = ((2 & 0xFF) << 8) | (1 << 24);
  rects.setAll(
    2 * layoutRectFloats,
    <double>[textRect.left, textRect.top, textRect.width, textRect.height],
  );

  final resolved = config.resolveFor(modeOverride);
  final textBytes = <int>[];
  (int, int) intern(String text) {
    if (text.isEmpty) {
      return (0, 0);
    }
    final off = textBytes.length;
    final encoded = utf8.encode(text);
    textBytes.addAll(encoded);
    return (off, encoded.length);
  }

  final fallbackSpan = intern(resolved.fallback);

  final rootVisual = Uint32List.fromList(VisualTable.defaults);
  _writeBits(rootVisual, VisualTable.background, _rgba(15, 23, 42));
  _writeF32(rootVisual, VisualTable.borderRadius, cornerRadius);

  final visualTable = !VisualTable.dense
      ? TableReader.sparse(
          key: VisualTable.key,
          slot: 0,
          words: VisualTable.words,
          rows: ByteData.sublistView(rootVisual),
          owners: const <int>[1],
        )
      : TableReader(
          key: VisualTable.key,
          slot: 0,
          words: VisualTable.words,
          rowCount: cap,
          rows: ByteData.sublistView(
            Uint32List.fromList(<int>[...VisualTable.defaults, ...rootVisual, ...VisualTable.defaults]),
          ),
        );

  final rootTypo = Uint32List.fromList(TypographyTable.defaults);
  _writeBits(rootTypo, TypographyTable.color, textColorRgba ?? dateTextStageTextColorRgba);
  _writeF32(rootTypo, TypographyTable.fontSize, fontSize);
  _writeBits(rootTypo, TypographyTable.fontWeight, 700);
  _writeBits(rootTypo, TypographyTable.textAlign, textAlign);
  rootTypo[0] = ((1 << TypographyTable.color.explicitBit) |
          (1 << TypographyTable.fontSize.explicitBit) |
          (1 << TypographyTable.fontWeight.explicitBit) |
          (1 << TypographyTable.textAlign.explicitBit)) &
      0xFFFFFFFF;

  final typoTable = !TypographyTable.dense
      ? TableReader.sparse(
          key: TypographyTable.key,
          slot: 1,
          words: TypographyTable.words,
          rows: ByteData.sublistView(rootTypo),
          owners: const <int>[1],
        )
      : TableReader(
          key: TypographyTable.key,
          slot: 1,
          words: TypographyTable.words,
          rowCount: cap,
          rows: ByteData.sublistView(
            Uint32List.fromList(<int>[...TypographyTable.defaults, ...rootTypo, ...TypographyTable.defaults]),
          ),
        );

  final dateTextRow = Uint32List.fromList(DateTextTable.defaults);
  _writeI64(dateTextRow, DateTextTable.startEpochS, resolved.startEpochS);
  _writeI64(dateTextRow, DateTextTable.targetEpochS, resolved.targetEpochS);
  _writeBits(dateTextRow, DateTextTable.mode, resolved.mode.wireValue);
  _writeStr(dateTextRow, DateTextTable.fallback, fallbackSpan.$1, fallbackSpan.$2);

  final dateTextTable = TableReader.sparse(
    key: DateTextTable.key,
    slot: 2,
    words: DateTextTable.words,
    rows: ByteData.sublistView(dateTextRow),
    owners: const <int>[2],
  );

  final tree = NvSceneTree(
    SceneReader(
      expectedSchema: schema,
      schemaHash: schema,
      frameId: Key64(frameId, 0),
      sceneEpoch: 1,
      dirtyResources: Uint32List(0),
      nodeCapacity: cap,
      rows: rows,
      rects: rects,
      textSlab: Uint8List.fromList(textBytes),
      childrenSlab: Uint32List.fromList(const <int>[2]),
      dirtyIndices: Uint32List(0),
      removedIds: Uint32List(0),
      tables: <TableReader>[visualTable, typoTable, dateTextTable],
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

  return DateTextSceneFrame(tree: tree, textRect: textRect);
}

void _writeBits(Uint32List row, FieldSpec f, int value) {
  final mask = f.bits >= 32 ? 0xFFFFFFFF : ((1 << f.bits) - 1) << f.shift;
  row[f.word] = (row[f.word] & ~mask & 0xFFFFFFFF) | ((value << f.shift) & mask);
}

void _writeF32(Uint32List row, FieldSpec f, double value) {
  final bits = (ByteData(4)..setFloat32(0, value, Endian.little)).getUint32(0, Endian.little);
  _writeBits(row, f, bits);
}

void _writeI64(Uint32List row, FieldSpec f, int value) {
  final bits = Key64.fromInt(value);
  row[f.word] = bits.lo;
  row[f.word + 1] = bits.hi;
}

void _writeStr(Uint32List row, FieldSpec f, int off, int len) {
  row[f.word] = off;
  row[f.word + 1] = len;
}

/// Live web-safe Flutter stage widget painting `nv.date_text` scenes via [NvScenePainter] +
/// [NvDateTextTablePainter].
final class NvDateTextSceneStage extends LeafRenderObjectWidget {
  const NvDateTextSceneStage({
    super.key,
    required this.config,
    this.fixedNowEpochS,
    this.modeOverride,
    this.fontSize = 36.0,
    this.textColorRgba,
    this.textAlign = NvTextAlign.center,
    this.cornerRadius = 12.0,
    this.onFrameBuilt,
  });

  final DateTextShowcaseConfig config;
  final int? fixedNowEpochS;
  final DateTextModeOption? modeOverride;
  final double fontSize;
  final int? textColorRgba;
  final int textAlign;
  final double cornerRadius;
  final void Function(int generation)? onFrameBuilt;

  @override
  RenderObject createRenderObject(BuildContext context) => _RenderDateTextSceneStage(
        config: config,
        fixedNowEpochS: fixedNowEpochS,
        modeOverride: modeOverride,
        fontSize: fontSize,
        textColorRgba: textColorRgba,
        textAlign: textAlign,
        cornerRadius: cornerRadius,
        onFrameBuilt: onFrameBuilt,
      );

  @override
  void updateRenderObject(
    BuildContext context,
    covariant _RenderDateTextSceneStage renderObject,
  ) {
    renderObject
      ..onFrameBuilt = onFrameBuilt
      ..updateProps(
        config: config,
        fixedNowEpochS: fixedNowEpochS,
        modeOverride: modeOverride,
        fontSize: fontSize,
        textColorRgba: textColorRgba,
        textAlign: textAlign,
        cornerRadius: cornerRadius,
      );
  }
}

final class _RenderDateTextSceneStage extends RenderBox {
  _RenderDateTextSceneStage({
    required DateTextShowcaseConfig config,
    required int? fixedNowEpochS,
    required DateTextModeOption? modeOverride,
    required double fontSize,
    required int? textColorRgba,
    required int textAlign,
    required double cornerRadius,
    required this.onFrameBuilt,
  })  : _config = config,
        _fixedNowEpochS = fixedNowEpochS,
        _modeOverride = modeOverride,
        _fontSize = fontSize,
        _textColorRgba = textColorRgba,
        _textAlign = textAlign,
        _cornerRadius = cornerRadius {
    _tablePainter = _createTablePainter(fixedNowEpochS);
    _painter = NvScenePainter(tablePainters: <NvTablePainter>[_tablePainter]);
  }

  DateTextShowcaseConfig _config;
  int? _fixedNowEpochS;
  DateTextModeOption? _modeOverride;
  double _fontSize;
  int? _textColorRgba;
  int _textAlign;
  double _cornerRadius;
  void Function(int generation)? onFrameBuilt;

  int _generation = 0;
  int _lastReportedGen = 0;
  bool _disposed = false;

  late NvDateTextTablePainter _tablePainter;
  late NvScenePainter _painter;

  DateTextSceneFrame? _cachedFrame;
  Size? _cachedSize;

  static NvDateTextTablePainter _createTablePainter(int? fixedNowEpochS) =>
      fixedNowEpochS != null
          ? NvDateTextTablePainter.fixedNow(fixedNowEpochS)
          : NvDateTextTablePainter();

  void _bindRepaint(bool listen) {
    final repaint = _tablePainter.repaint;
    if (repaint == null) {
      return;
    }
    if (listen) {
      repaint.addListener(markNeedsPaint);
    } else {
      repaint.removeListener(markNeedsPaint);
    }
  }

  @override
  void attach(PipelineOwner owner) {
    super.attach(owner);
    _bindRepaint(true);
  }

  @override
  void detach() {
    _bindRepaint(false);
    super.detach();
  }

  void updateProps({
    required DateTextShowcaseConfig config,
    required int? fixedNowEpochS,
    required DateTextModeOption? modeOverride,
    required double fontSize,
    required int? textColorRgba,
    required int textAlign,
    required double cornerRadius,
  }) {
    var dirty = false;
    if (_fixedNowEpochS != fixedNowEpochS) {
      if (attached) {
        _bindRepaint(false);
      }
      _painter.dispose();
      _fixedNowEpochS = fixedNowEpochS;
      _tablePainter = _createTablePainter(fixedNowEpochS);
      _painter = NvScenePainter(tablePainters: <NvTablePainter>[_tablePainter]);
      if (attached) {
        _bindRepaint(true);
      }
      dirty = true;
    }
    if (_config != config ||
        _modeOverride != modeOverride ||
        _fontSize != fontSize ||
        _textColorRgba != textColorRgba ||
        _textAlign != textAlign ||
        _cornerRadius != cornerRadius) {
      _config = config;
      _modeOverride = modeOverride;
      _fontSize = fontSize;
      _textColorRgba = textColorRgba;
      _textAlign = textAlign;
      _cornerRadius = cornerRadius;
      _cachedFrame = null;
      dirty = true;
    }
    if (dirty) {
      markNeedsPaint();
    }
  }

  @override
  void performLayout() {
    final nextSize = constraints.constrain(DateTextShowcaseConfig.defaultStageSize);
    if (nextSize != _cachedSize) {
      _cachedFrame = null;
    }
    size = nextSize;
  }

  DateTextSceneFrame _ensureFrame(Size stageSize) {
    final existing = _cachedFrame;
    if (existing != null && _cachedSize == stageSize) {
      return existing;
    }
    _generation++;
    final built = buildDateTextSceneFrame(
      _config,
      stageSize,
      frameId: _generation,
      cornerRadius: _cornerRadius,
      modeOverride: _modeOverride,
      fontSize: _fontSize,
      textColorRgba: _textColorRgba,
      textAlign: _textAlign,
    );
    _cachedFrame = built;
    _cachedSize = stageSize;
    return built;
  }

  @override
  void paint(PaintingContext context, Offset offset) {
    if (size.isEmpty) {
      return;
    }
    final frame = _ensureFrame(size);
    _painter.paint(context.canvas, frame.tree, offset);
    if (onFrameBuilt != null && _lastReportedGen != _generation) {
      _lastReportedGen = _generation;
      final g = _generation;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (_disposed || !attached) {
          return;
        }
        onFrameBuilt?.call(g);
      });
    }
  }

  @override
  void dispose() {
    _disposed = true;
    _bindRepaint(false);
    _painter.dispose();
    super.dispose();
  }
}
