import 'dart:async';
import 'dart:typed_data';

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_date_text_flutter/nativeview_date_text_flutter.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';

final _dateTextShape =
    TableShape(DateTextTable.key, DateTextTable.words, !DateTextTable.dense, DateTextTable.defaults);

NvSceneTree _dateTextScene({
  int startEpochS = 0,
  int targetEpochS = 0,
  int mode = NvDateTextMode.timer,
  String fallback = '',
  int? color,
  int? ancestorColor,
  double? fontSize,
  int? textAlign,
  double? letterSpacing,
  int? textDecoration,
  double borderRadius = 0.0,
  Rect textRect = const Rect.fromLTWH(0, 0, 200, 32),
}) {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 200, 32));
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
  if (ancestorColor != null) {
    b
      ..bits(typographyShape, root, TypographyTable.color, ancestorColor)
      ..explicit(typographyShape, root, <FieldSpec>[TypographyTable.color]);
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
  if (textAlign != null) {
    b.bits(typographyShape, node, TypographyTable.textAlign, textAlign);
    explicitFields.add(TypographyTable.textAlign);
  }
  if (letterSpacing != null) {
    b.f32(typographyShape, node, TypographyTable.letterSpacing, letterSpacing);
    explicitFields.add(TypographyTable.letterSpacing);
  }
  if (textDecoration != null) {
    b.bits(typographyShape, node, TypographyTable.textDecoration, textDecoration);
    explicitFields.add(TypographyTable.textDecoration);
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

(int minX, int maxX) _glyphXBounds(Uint8List px, int width, int height) {
  var minX = width;
  var maxX = -1;
  for (var y = 0; y < height; y++) {
    for (var x = 0; x < width; x++) {
      if (pixelAt(px, width, x, y).$4 > 32) {
        if (x < minX) minX = x;
        if (x > maxX) maxX = x;
      }
    }
  }
  return (minX, maxX);
}

void main() {
  test('paints date/timer glyphs and honors ancestor Typography color, textAlign, letterSpacing, and textDecoration',
      () async {
    final painter = NvScenePainter(
      tablePainters: <NvTablePainter>[NvDateTextTablePainter.fixedNow(1000)],
    );

    final datePx = await rasterize(200, 32, (c) {
      final saves = c.getSaveCount();
      painter.paint(
        c,
        _dateTextScene(
          targetEpochS: 1709215509,
          mode: NvDateTextMode.date,
          ancestorColor: packRgba(220, 38, 38),
          fontSize: 16.0,
        ),
        Offset.zero,
      );
      expect(c.getSaveCount(), saves);
    });
    expect(_countOpaqueColor(datePx, 200, 32, 220, 38, 38), greaterThan(20),
        reason: 'date glyphs painted in inherited ancestor red');

    // textAlign: right shifts glyph bounds far right compared to start.
    final startBounds = _glyphXBounds(datePx, 200, 32);
    final rightPx = await rasterize(200, 32, (c) {
      painter.paint(
        c,
        _dateTextScene(
          mode: NvDateTextMode.timer,
          fallback: '0:42',
          color: packRgba(16, 185, 129),
          fontSize: 16.0,
          textAlign: NvTextAlign.right,
        ),
        Offset.zero,
      );
    });
    final rightBounds = _glyphXBounds(rightPx, 200, 32);
    expect(rightBounds.$1, greaterThan(startBounds.$1 + 60), reason: 'right alignment shifts glyphs right');

    // letterSpacing widens rendered glyph bounding box.
    final tightPx = await rasterize(200, 32, (c) {
      painter.paint(
        c,
        _dateTextScene(mode: NvDateTextMode.timer, fallback: '1:05', color: packRgba(0, 0, 0), fontSize: 14.0),
        Offset.zero,
      );
    });
    final widePx = await rasterize(200, 32, (c) {
      painter.paint(
        c,
        _dateTextScene(
          mode: NvDateTextMode.timer,
          fallback: '1:05',
          color: packRgba(0, 0, 0),
          fontSize: 14.0,
          letterSpacing: 8.0,
        ),
        Offset.zero,
      );
    });
    final tightBounds = _glyphXBounds(tightPx, 200, 32);
    final wideBounds = _glyphXBounds(widePx, 200, 32);
    expect(wideBounds.$2 - wideBounds.$1, greaterThan((tightBounds.$2 - tightBounds.$1) + 15),
        reason: 'letterSpacing widens glyph span');

    // textDecoration draws an underline across the space gap (Ahem glyphs are solid blocks).
    final plainSpacedPx = await rasterize(200, 32, (c) {
      painter.paint(
        c,
        _dateTextScene(
          mode: NvDateTextMode.timer,
          fallback: '1 5',
          color: packRgba(0, 0, 0),
          fontSize: 14.0,
        ),
        Offset.zero,
      );
    });
    final underlinedPx = await rasterize(200, 32, (c) {
      painter.paint(
        c,
        _dateTextScene(
          mode: NvDateTextMode.timer,
          fallback: '1 5',
          color: packRgba(0, 0, 0),
          fontSize: 14.0,
          textDecoration: NvTextDecoration.underline,
        ),
        Offset.zero,
      );
    });
    expect(
      _countOpaqueColor(underlinedPx, 200, 32, 0, 0, 0),
      greaterThan(_countOpaqueColor(plainSpacedPx, 200, 32, 0, 0, 0)),
      reason: 'underline decoration adds ink pixels across space gap',
    );
    painter.dispose();
  });

  test('live timer repaint path skips clock on static modes, ticks while active, and stops when finished or detached',
      () async {
    var clockReads = 0;
    var now = 1000;
    final datePainter = NvDateTextTablePainter(
      nowEpochSeconds: () {
        clockReads++;
        return now;
      },
      tickInterval: const Duration(milliseconds: 50),
    );
    final scenePainter = NvScenePainter(tablePainters: <NvTablePainter>[datePainter]);
    final ticked = Completer<void>();
    var tickCount = 0;
    void onRepaint() {
      tickCount++;
      if (!ticked.isCompleted) ticked.complete();
    }

    datePainter.repaint!.addListener(onRepaint);

    // Static modes (date, time, fallback-only timer) must never read clock or arm timer.
    await rasterize(200, 32, (c) {
      scenePainter.paint(c, _dateTextScene(targetEpochS: 1709215509, mode: NvDateTextMode.date), Offset.zero);
      scenePainter.paint(c, _dateTextScene(targetEpochS: 1709215509, mode: NvDateTextMode.time), Offset.zero);
      scenePainter.paint(c, _dateTextScene(mode: NvDateTextMode.timer, fallback: 'IDLE'), Offset.zero);
    });
    expect(clockReads, 0, reason: 'static modes never read clock');
    expect(datePainter.hasPendingTick, isFalse, reason: 'static modes never arm repaint timer');

    // Active boundedCountdown [1000, 1060] at now=1000 arms timer and fires repaint.
    await rasterize(200, 32, (c) {
      scenePainter.paint(
        c,
        _dateTextScene(startEpochS: 1000, targetEpochS: 1060, mode: NvDateTextMode.boundedCountdown),
        Offset.zero,
      );
      expect(datePainter.hasPendingTick, isTrue);
    });
    expect(clockReads, 1);
    await ticked.future.timeout(const Duration(seconds: 2));
    expect(tickCount, 1);
    expect(datePainter.hasPendingTick, isFalse);

    // Completed boundedCountdown (now >= target) does not re-arm timer.
    now = 1060;
    await rasterize(200, 32, (c) {
      scenePainter.paint(
        c,
        _dateTextScene(startEpochS: 1000, targetEpochS: 1060, mode: NvDateTextMode.boundedCountdown),
        Offset.zero,
      );
    });
    expect(datePainter.hasPendingTick, isFalse, reason: 'completed countdown stops repainting');

    // Detaching listener cancels pending timer immediately.
    now = 1020;
    await rasterize(200, 32, (c) {
      scenePainter.paint(
        c,
        _dateTextScene(startEpochS: 1000, targetEpochS: 1060, mode: NvDateTextMode.boundedCountdown),
        Offset.zero,
      );
      expect(datePainter.hasPendingTick, isTrue);
      datePainter.repaint!.removeListener(onRepaint);
      expect(datePainter.hasPendingTick, isFalse, reason: 'detach cancels pending timer');
    });
    scenePainter.dispose();
  });

  test('clips borderRadius and handles empty rects cleanly', () async {
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[NvDateTextTablePainter.fixedNow(1000)]);

    final clippedPx = await rasterize(200, 32, (c) {
      painter.paint(
        c,
        _dateTextScene(
          mode: NvDateTextMode.timer,
          fallback: 'MMMMMMMMMM',
          color: packRgba(0, 0, 0),
          fontSize: 24.0,
          borderRadius: 16.0,
        ),
        Offset.zero,
      );
    });
    expect(pixelAt(clippedPx, 200, 0, 0).$4, 0, reason: 'corner clipped by borderRadius');

    final emptyPx = await rasterize(200, 32, (c) {
      final saves = c.getSaveCount();
      painter.paint(c, _dateTextScene(fallback: 'EMPTY', textRect: Rect.zero), Offset.zero);
      expect(c.getSaveCount(), saves);
    });
    expect(_countOpaqueColor(emptyPx, 200, 32, 0, 0, 0), 0);
    painter.dispose();
  });
}
