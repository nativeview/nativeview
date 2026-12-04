import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_gauge_flutter/nativeview_gauge_flutter.dart';

final _gaugeShape = TableShape(GaugeTable.key, GaugeTable.words, !GaugeTable.dense, GaugeTable.defaults);

NvSceneTree _gaugeScene({
  required double value,
  double min = 0.0,
  double max = 100.0,
  int style = NvGaugeStyle.linear,
  int? tint,
  int? ancestorTextColor,
  String valueText = '',
  double borderRadius = 0.0,
  Rect gaugeRect = const Rect.fromLTWH(0, 0, 100, 100),
}) {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
  final node = b.node(gaugeRect, parent: root);
  b
    ..pinSlot(_gaugeShape, 25)
    ..f32(_gaugeShape, node, GaugeTable.value, value)
    ..f32(_gaugeShape, node, GaugeTable.min, min)
    ..f32(_gaugeShape, node, GaugeTable.max, max)
    ..bits(_gaugeShape, node, GaugeTable.style, style)
    ..primarySlot(node, 25);
  if (valueText.isNotEmpty) {
    b.str(_gaugeShape, node, GaugeTable.valueText, valueText);
  }
  if (tint != null) {
    b.optBits(_gaugeShape, node, GaugeTable.tint, tint);
  }
  if (ancestorTextColor != null) {
    b
      ..bits(typographyShape, root, TypographyTable.color, ancestorTextColor)
      ..explicit(typographyShape, root, <FieldSpec>[TypographyTable.color]);
  }
  if (borderRadius > 0.0) {
    b.f32(visualShape, node, VisualTable.borderRadius, borderRadius);
  }
  return b.tree();
}

void main() {
  test('linear gauge reflects fill fraction, custom tint, and inherited ancestor Typography color fallback', () async {
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[NvGaugeTablePainter()]);
    final tint = packRgba(16, 185, 129);

    final quarterPx = await rasterize(100, 100, (c) {
      final saves = c.getSaveCount();
      painter.paint(c, _gaugeScene(value: 25, style: NvGaugeStyle.linear, tint: tint), Offset.zero);
      expect(c.getSaveCount(), saves);
    });
    expect(pixelAt(quarterPx, 100, 12, 50), (16, 185, 129, 255), reason: '25% filled region');
    expect(pixelAt(quarterPx, 100, 75, 50).$4, lessThan(80), reason: 'unfilled track region');

    final inheritedPx = await rasterize(100, 100, (c) {
      painter.paint(
        c,
        _gaugeScene(value: 75, style: NvGaugeStyle.linearCapacity, ancestorTextColor: packRgba(234, 88, 12)),
        Offset.zero,
      );
    });
    expect(pixelAt(inheritedPx, 100, 60, 50), (234, 88, 12, 255),
        reason: 'missing tint falls back to ancestor Typography.color');
    expect(pixelAt(inheritedPx, 100, 90, 50).$4, lessThan(80), reason: 'x=90 remains track');
    painter.dispose();
  });

  test('circular gauge paints arc sweep and centered valueText honoring ancestor Typography color', () async {
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[NvGaugeTablePainter()]);
    final tint = packRgba(59, 130, 246);

    final halfPx = await rasterize(100, 100, (c) {
      painter.paint(
        c,
        _gaugeScene(
          value: 50,
          style: NvGaugeStyle.circular,
          tint: tint,
          ancestorTextColor: packRgba(220, 38, 38),
          valueText: '50',
        ),
        Offset.zero,
      );
    });
    expect(pixelAt(halfPx, 100, 94, 50), (59, 130, 246, 255), reason: 'right arc filled at 50%');
    expect(pixelAt(halfPx, 100, 6, 50).$4, lessThan(80), reason: 'left ring stays track at 50%');

    var redTextPixels = 0;
    for (var y = 38; y < 62; y++) {
      for (var x = 35; x < 65; x++) {
        final p = pixelAt(halfPx, 100, x, y);
        if (p.$4 > 32 && p.$1 > 180 && p.$2 < 80) {
          redTextPixels++;
        }
      }
    }
    expect(redTextPixels, greaterThan(10), reason: 'valueText painted in ancestor Typography color');
    painter.dispose();
  });

  test('degenerate bounds, rounded clip, and empty rects are safe', () async {
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[NvGaugeTablePainter()]);
    final tint = packRgba(239, 68, 68);

    final badRangePx = await rasterize(100, 100, (c) {
      painter.paint(c, _gaugeScene(value: 50, min: 100, max: 50, style: NvGaugeStyle.linear, tint: tint), Offset.zero);
    });
    expect(pixelAt(badRangePx, 100, 10, 50).$4, lessThan(80), reason: 'degenerate range paints 0% fill');

    final clippedPx = await rasterize(100, 100, (c) {
      painter.paint(
        c,
        _gaugeScene(
          value: 100,
          style: NvGaugeStyle.linear,
          tint: tint,
          borderRadius: 20.0,
          gaugeRect: const Rect.fromLTWH(0, 0, 100, 12),
        ),
        Offset.zero,
      );
    });
    expect(pixelAt(clippedPx, 100, 50, 6), (239, 68, 68, 255));
    expect(pixelAt(clippedPx, 100, 0, 0).$4, 0, reason: 'corner clipped by borderRadius');

    final emptyPx = await rasterize(100, 100, (c) {
      final saves = c.getSaveCount();
      painter.paint(c, _gaugeScene(value: 50, gaugeRect: Rect.zero), Offset.zero);
      expect(c.getSaveCount(), saves);
    });
    expect(pixelAt(emptyPx, 100, 50, 50).$4, 0);
    painter.dispose();
  });
}
