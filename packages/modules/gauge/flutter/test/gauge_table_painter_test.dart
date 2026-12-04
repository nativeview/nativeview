import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nve_flutter/nve_flutter.dart';
import 'package:nve_flutter_test_support/nve_flutter_test_support.dart';
import 'package:nve_gauge_flutter/nve_gauge_flutter.dart';

final _gaugeShape = TableShape(GaugeTable.key, GaugeTable.words, !GaugeTable.dense, GaugeTable.defaults);

NveSceneTree _gaugeScene({
  required double value,
  double min = 0.0,
  double max = 100.0,
  int style = NveGaugeStyle.linear,
  int? tint,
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
  if (borderRadius > 0.0) {
    b.f32(visualShape, node, VisualTable.borderRadius, borderRadius);
  }
  return b.tree();
}

void main() {
  test('linear gauge reflects fill fraction and custom tint', () async {
    final painter = NveScenePainter(tablePainters: <NveTablePainter>[NveGaugeTablePainter()]);
    final tint = packRgba(16, 185, 129);

    final quarterPx = await rasterize(100, 100, (c) {
      final saves = c.getSaveCount();
      painter.paint(c, _gaugeScene(value: 25, style: NveGaugeStyle.linear, tint: tint), Offset.zero);
      expect(c.getSaveCount(), saves);
    });
    // Center row y=50: x=12 is filled (opaque tint), x=75 is track only (low alpha).
    expect(pixelAt(quarterPx, 100, 12, 50), (16, 185, 129, 255), reason: '25% filled region');
    expect(pixelAt(quarterPx, 100, 75, 50).$4, lessThan(80), reason: 'unfilled track region');

    final threeQuarterPx = await rasterize(100, 100, (c) {
      painter.paint(c, _gaugeScene(value: 75, style: NveGaugeStyle.linearCapacity, tint: tint), Offset.zero);
    });
    expect(pixelAt(threeQuarterPx, 100, 60, 50), (16, 185, 129, 255), reason: '75% reaches x=60');
    expect(pixelAt(threeQuarterPx, 100, 90, 50).$4, lessThan(80), reason: 'x=90 remains track');
    painter.dispose();
  });

  test('circular gauge paints arc sweep and centered valueText', () async {
    final painter = NveScenePainter(tablePainters: <NveTablePainter>[NveGaugeTablePainter()]);
    final tint = packRgba(59, 130, 246);

    final halfPx = await rasterize(100, 100, (c) {
      painter.paint(
        c,
        _gaugeScene(value: 50, style: NveGaugeStyle.circular, tint: tint, valueText: '50'),
        Offset.zero,
      );
    });
    // Ring radius ~44, centered at (50,50): right side (94,50) is inside 0..180 deg sweep, left side (6,50) is track.
    expect(pixelAt(halfPx, 100, 94, 50), (59, 130, 246, 255), reason: 'right arc filled at 50%');
    expect(pixelAt(halfPx, 100, 6, 50).$4, lessThan(80), reason: 'left ring stays track at 50%');

    // Verify centered valueText painted non-empty pixels inside the ring interior.
    var interiorNonEmpty = 0;
    for (var y = 38; y < 62; y++) {
      for (var x = 35; x < 65; x++) {
        if (pixelAt(halfPx, 100, x, y).$4 > 0) {
          interiorNonEmpty++;
        }
      }
    }
    expect(interiorNonEmpty, greaterThan(10), reason: 'valueText painted inside circular gauge');
    painter.dispose();
  });

  test('degenerate bounds, rounded clip, and empty rects are safe', () async {
    final painter = NveScenePainter(tablePainters: <NveTablePainter>[NveGaugeTablePainter()]);
    final tint = packRgba(239, 68, 68);

    // max <= min clamps cleanly to 0% (track only, no filled bar).
    final badRangePx = await rasterize(100, 100, (c) {
      painter.paint(c, _gaugeScene(value: 50, min: 100, max: 50, style: NveGaugeStyle.linear, tint: tint), Offset.zero);
    });
    expect(pixelAt(badRangePx, 100, 10, 50).$4, lessThan(80), reason: 'degenerate range paints 0% fill');

    // Rounded clip cuts off corner of full-height linear bar.
    final clippedPx = await rasterize(100, 100, (c) {
      painter.paint(
        c,
        _gaugeScene(
          value: 100,
          style: NveGaugeStyle.linear,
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
