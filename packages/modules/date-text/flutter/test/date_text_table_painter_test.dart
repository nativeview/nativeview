import 'dart:typed_data';

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nve_date_text_flutter/nve_date_text_flutter.dart';
import 'package:nve_flutter/nve_flutter.dart';
import 'package:nve_flutter_test_support/nve_flutter_test_support.dart';

final _dateTextShape =
    TableShape(DateTextTable.key, DateTextTable.words, !DateTextTable.dense, DateTextTable.defaults);

NveSceneTree _dateTextScene({
  int startEpochS = 0,
  int targetEpochS = 0,
  int mode = NveDateTextMode.timer,
  String fallback = '',
  int? color,
  double? fontSize,
  double borderRadius = 0.0,
  Rect textRect = const Rect.fromLTWH(0, 0, 140, 32),
}) {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 140, 32));
  final node = b.node(textRect, parent: root);
  b
    ..pinSlot(_dateTextShape, 27)
    ..i64(_dateTextShape, node, DateTextTable.startEpochS, startEpochS)
    ..i64(_dateTextShape, node, DateTextTable.targetEpochS, targetEpochS)
    ..bits(_dateTextShape, node, DateTextTable.mode, mode)
    ..primarySlot(node, 27);
  if (fallback.isNotEmpty) {
    b.str(_dateTextShape, node, DateTextTable.fallback, fallback);
  }
  final explicitFields = <FieldSpec>[];
  if (color != null) {
    b.bits(typographyShape, node, TypographyTable.color, color);
    explicitFields.add(TypographyTable.color);
  }
  if (fontSize != null) {
    b.f32(typographyShape, node, TypographyTable.fontSize, fontSize);
    explicitFields.add(TypographyTable.fontSize);
  }
  if (explicitFields.isNotEmpty) {
    b.explicit(typographyShape, node, explicitFields);
  }
  if (borderRadius > 0.0) {
    b.f32(visualShape, node, VisualTable.borderRadius, borderRadius);
  }
  return b.tree();
}

int _countOpaqueColor(Uint8List px, int width, int height, int r, int g, int b) {
  var count = 0;
  for (var y = 0; y < height; y++) {
    for (var x = 0; x < width; x++) {
      final p = pixelAt(px, width, x, y);
      if (p.$4 > 32 && (p.$1 - r).abs() <= 20 && (p.$2 - g).abs() <= 20 && (p.$3 - b).abs() <= 20) {
        count++;
      }
    }
  }
  return count;
}

void main() {
  test('paints non-empty formatted date/timer glyphs and respects Typography color', () async {
    final painter = NveScenePainter(
      tablePainters: <NveTablePainter>[NveDateTextTablePainter.fixedNow(1000)],
    );

    final datePx = await rasterize(140, 32, (c) {
      final saves = c.getSaveCount();
      painter.paint(
        c,
        _dateTextScene(
          targetEpochS: 1709215509,
          mode: NveDateTextMode.date,
          color: packRgba(220, 38, 38),
          fontSize: 18.0,
        ),
        Offset.zero,
      );
      expect(c.getSaveCount(), saves);
    });
    expect(_countOpaqueColor(datePx, 140, 32, 220, 38, 38), greaterThan(20), reason: 'date glyphs painted in red');

    final timerPx = await rasterize(140, 32, (c) {
      painter.paint(
        c,
        _dateTextScene(
          startEpochS: 1000,
          targetEpochS: 1095,
          mode: NveDateTextMode.boundedCountdown,
          color: packRgba(16, 185, 129),
          fontSize: 18.0,
        ),
        Offset.zero,
      );
    });
    expect(_countOpaqueColor(timerPx, 140, 32, 16, 185, 129), greaterThan(15), reason: 'countdown painted in green');
    expect(timerPx, isNot(equals(datePx)), reason: 'distinct formatted strings produce distinct pixels');

    final fallbackPx = await rasterize(140, 32, (c) {
      painter.paint(
        c,
        _dateTextScene(mode: NveDateTextMode.timer, fallback: 'IDLE', color: packRgba(59, 130, 246), fontSize: 18.0),
        Offset.zero,
      );
    });
    expect(_countOpaqueColor(fallbackPx, 140, 32, 59, 130, 246), greaterThan(15), reason: 'fallback text painted');
    painter.dispose();
  });

  test('clips borderRadius and handles empty rects cleanly', () async {
    final painter = NveScenePainter(tablePainters: <NveTablePainter>[NveDateTextTablePainter.fixedNow(1000)]);

    final clippedPx = await rasterize(140, 32, (c) {
      painter.paint(
        c,
        _dateTextScene(
          mode: NveDateTextMode.timer,
          fallback: 'MMMMMMMMMM',
          color: packRgba(0, 0, 0),
          fontSize: 24.0,
          borderRadius: 16.0,
        ),
        Offset.zero,
      );
    });
    expect(pixelAt(clippedPx, 140, 0, 0).$4, 0, reason: 'corner clipped by borderRadius');

    final emptyPx = await rasterize(140, 32, (c) {
      final saves = c.getSaveCount();
      painter.paint(c, _dateTextScene(fallback: 'EMPTY', textRect: Rect.zero), Offset.zero);
      expect(c.getSaveCount(), saves);
    });
    expect(_countOpaqueColor(emptyPx, 140, 32, 0, 0, 0), 0);
    painter.dispose();
  });
}
