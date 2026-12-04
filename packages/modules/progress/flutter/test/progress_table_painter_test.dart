import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nve_flutter/nve_flutter.dart';
import 'package:nve_flutter_test_support/nve_flutter_test_support.dart';
import 'package:nve_progress_flutter/nve_progress_flutter.dart';

final _progressShape =
    TableShape(ProgressTable.key, ProgressTable.words, !ProgressTable.dense, ProgressTable.defaults);

NveSceneTree _progressScene({
  double value = 0.0,
  double total = 1.0,
  bool indeterminate = false,
  bool countsDown = false,
  int timerStartS = 0,
  int timerEndS = 0,
  int? tint,
  double borderRadius = 0.0,
  Rect barRect = const Rect.fromLTWH(0, 0, 100, 20),
}) {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 100, 20));
  final node = b.node(barRect, parent: root);
  b
    ..pinSlot(_progressShape, 26)
    ..f32(_progressShape, node, ProgressTable.value, value)
    ..f32(_progressShape, node, ProgressTable.total, total)
    ..bits(_progressShape, node, ProgressTable.indeterminate, indeterminate ? 1 : 0)
    ..bits(_progressShape, node, ProgressTable.countsDown, countsDown ? 1 : 0)
    ..i64(_progressShape, node, ProgressTable.timerStartS, timerStartS)
    ..i64(_progressShape, node, ProgressTable.timerEndS, timerEndS)
    ..primarySlot(node, 26);
  if (tint != null) {
    b.optBits(_progressShape, node, ProgressTable.tint, tint);
  }
  if (borderRadius > 0.0) {
    b.f32(visualShape, node, VisualTable.borderRadius, borderRadius);
  }
  return b.tree();
}

void main() {
  test('determinate, countsDown, indeterminate, and timer progress render exact segments', () async {
    final tint = packRgba(37, 99, 235);
    final painter = NveScenePainter(
      tablePainters: <NveTablePainter>[NveProgressTablePainter.fixedNow(1025)],
    );

    final halfPx = await rasterize(100, 20, (c) {
      final saves = c.getSaveCount();
      painter.paint(c, _progressScene(value: 50, total: 100, tint: tint), Offset.zero);
      expect(c.getSaveCount(), saves);
    });
    expect(pixelAt(halfPx, 100, 25, 10), (37, 99, 235, 255), reason: '50% filled on left half');
    expect(pixelAt(halfPx, 100, 75, 10).$4, lessThan(80), reason: '50% unfilled on right half');

    // Timer interval [1000, 1100] at fixed now=1025 with countsDown=true -> 75% remaining.
    final timerPx = await rasterize(100, 20, (c) {
      painter.paint(
        c,
        _progressScene(timerStartS: 1000, timerEndS: 1100, countsDown: true, tint: tint),
        Offset.zero,
      );
    });
    expect(pixelAt(timerPx, 100, 65, 10), (37, 99, 235, 255), reason: '75% countdown fills x=65');
    expect(pixelAt(timerPx, 100, 90, 10).$4, lessThan(80), reason: 'x=90 remains track');

    // Indeterminate paints a centered capsule (~32.5..67.5).
    final indPx = await rasterize(100, 20, (c) {
      painter.paint(c, _progressScene(indeterminate: true, tint: tint), Offset.zero);
    });
    expect(pixelAt(indPx, 100, 10, 10).$4, lessThan(80), reason: 'left side is track');
    expect(pixelAt(indPx, 100, 50, 10), (37, 99, 235, 255), reason: 'center capsule filled');
    expect(pixelAt(indPx, 100, 90, 10).$4, lessThan(80), reason: 'right side is track');
    painter.dispose();
  });

  test('invalid total, rounded clip, and empty rect are handled safely', () async {
    final tint = packRgba(234, 88, 12);
    final painter = NveScenePainter(tablePainters: <NveTablePainter>[NveProgressTablePainter()]);

    final badTotalPx = await rasterize(100, 20, (c) {
      painter.paint(c, _progressScene(value: 10, total: 0, tint: tint), Offset.zero);
    });
    expect(pixelAt(badTotalPx, 100, 10, 10).$4, lessThan(80), reason: 'zero total renders 0%');

    final clippedPx = await rasterize(100, 20, (c) {
      painter.paint(
        c,
        _progressScene(value: 1, total: 1, tint: tint, borderRadius: 10.0, barRect: const Rect.fromLTWH(0, 0, 100, 10)),
        Offset.zero,
      );
    });
    expect(pixelAt(clippedPx, 100, 50, 5), (234, 88, 12, 255));
    expect(pixelAt(clippedPx, 100, 0, 0).$4, 0, reason: 'corner clipped by borderRadius');

    final emptyPx = await rasterize(100, 20, (c) {
      final saves = c.getSaveCount();
      painter.paint(c, _progressScene(value: 1, total: 1, barRect: Rect.zero), Offset.zero);
      expect(c.getSaveCount(), saves);
    });
    expect(pixelAt(emptyPx, 100, 50, 10).$4, 0);
    painter.dispose();
  });
}
