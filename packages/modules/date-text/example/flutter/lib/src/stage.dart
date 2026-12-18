/// Builds an in-memory web-safe [NvSceneTree] carrying `nv.date_text` ([DateTextTable]) + ancestor
/// [TypographyTable] inheritance and renders it through [NvScenePainter] +
/// [NvDateTextTablePainter] inside a Flutter [LeafRenderObjectWidget].
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import 'package:nativeview_date_text_flutter/nativeview_date_text_flutter.dart';
import 'package:nativeview_flutter/web.dart';
import 'package:nativeview_showcase/nativeview_showcase.dart';

import 'state.dart';

int _rgba(int r, int g, int b, [int a = 0xFF]) =>
    (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);

const _dateTextShape =
    TableShape(DateTextTable.key, DateTextTable.words, !DateTextTable.dense, DateTextTable.defaults);

/// Constructed scene frame for one rendered `nv.date_text` showcase frame.
final class DateTextSceneFrame implements SceneStageFrame {
  const DateTextSceneFrame({
    required this.tree,
    required this.textRect,
  });

  @override
  final NvSceneTree tree;
  final Rect textRect;

  @override
  NvSceneResources? get resources => null;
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

  final resolved = config.resolveFor(modeOverride);
  final b = SceneBuilder();
  final root = b.node(Rect.fromLTWH(0, 0, width, height));
  b
    ..bits(visualShape, root, VisualTable.background, _rgba(15, 23, 42))
    ..f32(visualShape, root, VisualTable.borderRadius, cornerRadius)
    // Inherited typography the `nv.date_text` node resolves from its parent.
    ..bits(typographyShape, root, TypographyTable.color, textColorRgba ?? dateTextStageTextColorRgba)
    ..f32(typographyShape, root, TypographyTable.fontSize, fontSize)
    ..bits(typographyShape, root, TypographyTable.fontWeight, 700)
    ..bits(typographyShape, root, TypographyTable.textAlign, textAlign)
    ..explicit(typographyShape, root, <FieldSpec>[
      TypographyTable.color,
      TypographyTable.fontSize,
      TypographyTable.fontWeight,
      TypographyTable.textAlign,
    ]);

  final dateText = b.node(textRect, parent: root);
  b
    ..primary(_dateTextShape, dateText)
    ..i64(_dateTextShape, dateText, DateTextTable.startEpochS, resolved.startEpochS)
    ..i64(_dateTextShape, dateText, DateTextTable.targetEpochS, resolved.targetEpochS)
    ..bits(_dateTextShape, dateText, DateTextTable.mode, resolved.mode.wireValue)
    ..str(_dateTextShape, dateText, DateTextTable.fallback, resolved.fallback);
  final tree = b.tree(frameId: Key64(frameId, 0), sceneEpoch: 1);

  return DateTextSceneFrame(tree: tree, textRect: textRect);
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
        _RenderDateTextSceneStage._createTablePainter(fixedNowEpochS),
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

final class _RenderDateTextSceneStage extends SceneStageBox<DateTextShowcaseConfig, DateTextSceneFrame> {
  _RenderDateTextSceneStage(
    this._tablePainter, {
    required DateTextShowcaseConfig config,
    required int? fixedNowEpochS,
    required DateTextModeOption? modeOverride,
    required double fontSize,
    required int? textColorRgba,
    required int textAlign,
    required double cornerRadius,
    required this.onFrameBuilt,
  })  : _fixedNowEpochS = fixedNowEpochS,
        _modeOverride = modeOverride,
        _fontSize = fontSize,
        _textColorRgba = textColorRgba,
        _textAlign = textAlign,
        _cornerRadius = cornerRadius,
        super(config, NvScenePainter(tablePainters: <NvTablePainter>[_tablePainter]));

  int? _fixedNowEpochS;
  DateTextModeOption? _modeOverride;
  double _fontSize;
  int? _textColorRgba;
  int _textAlign;
  double _cornerRadius;
  NvDateTextTablePainter _tablePainter;
  void Function(int generation)? onFrameBuilt;

  static NvDateTextTablePainter _createTablePainter(int? fixedNowEpochS) =>
      fixedNowEpochS != null ? NvDateTextTablePainter.fixedNow(fixedNowEpochS) : NvDateTextTablePainter();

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
    if (_fixedNowEpochS != fixedNowEpochS) {
      if (attached) {
        _bindRepaint(false);
      }
      _fixedNowEpochS = fixedNowEpochS;
      _tablePainter = _createTablePainter(fixedNowEpochS);
      scenePainter = NvScenePainter(tablePainters: <NvTablePainter>[_tablePainter]);
      if (attached) {
        _bindRepaint(true);
      }
    }
    this.config = config;
    if (_modeOverride != modeOverride ||
        _fontSize != fontSize ||
        _textColorRgba != textColorRgba ||
        _textAlign != textAlign ||
        _cornerRadius != cornerRadius) {
      _modeOverride = modeOverride;
      _fontSize = fontSize;
      _textColorRgba = textColorRgba;
      _textAlign = textAlign;
      _cornerRadius = cornerRadius;
      invalidateFrame();
    }
  }

  @override
  Size get preferredSize => DateTextShowcaseConfig.defaultStageSize;

  @override
  DateTextSceneFrame buildFrame(Size size, int generation) => buildDateTextSceneFrame(
        config,
        size,
        frameId: generation,
        cornerRadius: _cornerRadius,
        modeOverride: _modeOverride,
        fontSize: _fontSize,
        textColorRgba: _textColorRgba,
        textAlign: _textAlign,
      );

  @override
  void didPaintNewFrame(DateTextSceneFrame frame) {
    if (onFrameBuilt != null) afterFrame((g) => onFrameBuilt?.call(g));
  }

  @override
  void dispose() {
    _bindRepaint(false);
    super.dispose();
  }
}
