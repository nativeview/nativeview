import 'dart:ui' as ui;

import 'package:flutter/painting.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/src/scene_text_keys.dart';
import 'package:nativeview_flutter/src/scene_text_lines.dart';
import 'package:nativeview_host/nativeview_host.dart';

const _red = 0xFF0000FF, _black = 0xFF000000, _white = 0xFFFFFFFF;

NvRunKey _run(String text,
        {int lines = NvTextDecoration.underline,
        int style = NvTextDecorationStyle.solid,
        int? color = _red,
        int textColor = _black,
        double? thickness,
        double? offset,
        bool hidden = false}) =>
    NvRunKey(text,
        color: textColor,
        size: 20,
        decoration: lines,
        decorationStyle: style,
        decorationColor: color,
        decorationThickness: thickness,
        underlineOffset: offset,
        hidden: hidden);

Future<(List<int>, List<double>, int, int)> _renderPixels(List<NvRunKey> runs,
    {double width = 200, double scale = 1, TextDirection direction = TextDirection.ltr}) async {
  final painter = nvParagraphPainter(runs, align: TextAlign.start, textDirection: direction, maxLines: null)
    ..layout(minWidth: width, maxWidth: width);
  final recorder = ui.PictureRecorder();
  final canvas = Canvas(recorder)..scale(scale);
  nvPaintRunLines(canvas, painter, runs, Offset.zero, devicePixelRatio: scale, behind: true);
  painter.paint(canvas, Offset.zero);
  nvPaintRunLines(canvas, painter, runs, Offset.zero, devicePixelRatio: scale, behind: false);
  final w = (200 * scale).toInt(), h = (80 * scale).toInt();
  final image = await recorder.endRecording().toImage(w, h);
  final pixels = (await image.toByteData(format: ui.ImageByteFormat.rawRgba))!.buffer.asUint8List();
  return (pixels, [for (final m in painter.computeLineMetrics()) m.baseline], w, h);
}

/// The spans of rows with red in them, and the baselines of the lines of text.
Future<(List<(int, int)>, List<double>)> _paint(List<NvRunKey> runs,
    {double width = 200, double scale = 1, TextDirection direction = TextDirection.ltr, int x = -1}) async {
  final (pixels, baselines, w, h) = await _renderPixels(runs, width: width, scale: scale, direction: direction);
  bool red(int px, int y) {
    final at = (y * w + px) * 4;
    return pixels[at] > 180 && pixels[at + 1] < 80 && pixels[at + 3] > 180;
  }

  final spans = <(int, int)>[];
  for (var y = 0; y < h; y++) {
    final inked = x < 0 ? [for (var i = 0; i < w; i++) i].any((i) => red(i, y)) : red(x, y);
    if (!inked) continue;
    if (spans.isNotEmpty && spans.last.$2 == y) {
      spans.last = (spans.last.$1, y + 1);
    } else {
      spans.add((y, y + 1));
    }
  }
  return (spans, baselines);
}

void main() {
  test('a color alone stays with the text style of Flutter', () {
    final run = _run('ab');
    final style = (run.toSpan() as TextSpan).style!;
    expect(run.ownLines, isFalse);
    expect(style.decoration, TextDecoration.underline);
    expect(style.decorationColor, const Color(0xFFFF0000));
    expect((_run('ab', color: null).toSpan() as TextSpan).style!.decorationColor, isNull,
        reason: 'the color of the text');
    expect((_run('ab', hidden: true).toSpan() as TextSpan).style!.decoration, TextDecoration.none,
        reason: 'a hidden run paints no decoration');
  });

  test('a length of its own takes the line away from Flutter', () {
    for (final run in [_run('ab', thickness: 2), _run('ab', offset: 2)]) {
      expect(run.ownLines, isTrue);
      expect((run.toSpan() as TextSpan).style!.decoration, TextDecoration.none);
    }
    expect(_run('ab', thickness: 2, lines: 0).ownLines, isFalse);
  });

  test('every value is part of the key', () {
    final keys = {
      _run('a'),
      _run('a', color: null),
      _run('a', thickness: 1),
      _run('a', thickness: 2),
      _run('a', offset: 1),
    };
    expect(keys, hasLength(5));
    expect(_run('a', thickness: 1, offset: 2), _run('a', thickness: 1, offset: 2));
  });

  testWidgets('the underline has its thickness and starts at its offset', (tester) async {
    await tester.runAsync(() async {
      // Flutter tests use Ahem (solid 1em×1em squares down to baseline + descent); a space
      // between two glyphs exposes the full behind-glyph underline height.
      for (final scale in [1.0, 2.0, 3.0]) {
        final (spans, lines) = await _paint([_run('M M', thickness: 4, offset: 2)], scale: scale);
        expect(spans, hasLength(1));
        expect(spans[0].$2 - spans[0].$1, 4 * scale);
        expect(spans[0].$1, closeTo((lines[0] + 2) * scale, 1));
      }
      final (hair, _) = await _paint([_run('M M', thickness: 0, offset: 2)], scale: 2);
      expect(hair.single.$2 - hair.single.$1, 1, reason: 'zero is one pixel');
      final (raised, lines) = await _paint([_run('M M', thickness: 4, offset: -6)]);
      expect(raised.single.$1, closeTo(lines[0] - 6, 1));
    });
  });

  testWidgets('negative offset lies behind glyphs and line-through lies above them', (tester) async {
    await tester.runAsync(() async {
      for (final (line, expectCovered) in [(NvTextDecoration.underline, true), (NvTextDecoration.lineThrough, false)]) {
        final (pixels, _, w, h) = await _renderPixels([
          _run('M M', lines: line, textColor: _white, thickness: 4, offset: -8),
        ]);
        final redRows = <int>[];
        for (var y = 0; y < h; y++) {
          var count = 0;
          for (var x = 0; x < w; x++) {
            final at = (y * w + x) * 4;
            if (pixels[at] > 180 && pixels[at + 1] < 80 && pixels[at + 3] > 180) count++;
          }
          if (count > 8) redRows.add(y);
        }
        expect(redRows, hasLength(4));
        final mid = redRows[redRows.length ~/ 2];
        var whitePx = 0;
        for (var x = 0; x < w; x++) {
          final at = (mid * w + x) * 4;
          if (pixels[at] > 180 && pixels[at + 1] > 180 && pixels[at + 2] > 180 && pixels[at + 3] > 180) whitePx++;
        }
        expect(whitePx > 8, expectCovered, reason: 'line $line whitePx=$whitePx');
      }
    });
  });

  testWidgets('double, line-through, transparent color, nested link, wrapped lines and RTL', (tester) async {
    await tester.runAsync(() async {
      final (two, _) = await _paint([_run('M M', style: NvTextDecorationStyle.double, thickness: 2, offset: 2)]);
      expect([for (final s in two) s.$2 - s.$1], [2, 2]);
      expect(two[1].$1 - two[0].$1, 3);
      final (thin, _) = await _paint([_run('MMMM', lines: NvTextDecoration.lineThrough, thickness: 2)]);
      final (thick, _) = await _paint([_run('MMMM', lines: NvTextDecoration.lineThrough, thickness: 6)]);
      expect(thick.single.$2 - thick.single.$1, 6);
      expect((thin.single.$1 + thin.single.$2) / 2, closeTo((thick.single.$1 + thick.single.$2) / 2, 1));
      final (dAuto, _) =
          await _paint([_run('MMMM', lines: NvTextDecoration.lineThrough, style: NvTextDecorationStyle.double)]);
      final (dOff, _) = await _paint([
        _run('MMMM', lines: NvTextDecoration.lineThrough, style: NvTextDecorationStyle.double, offset: 5),
      ]);
      expect(dOff, dAuto, reason: 'underline offset must not alter double line-through');
      final (clearText, _) = await _paint([_run('MMMM', textColor: 0, thickness: 3, offset: 2)]);
      expect(clearText.single.$2 - clearText.single.$1, 3, reason: 'explicit line color under transparent text');
      final (clearLine, _) = await _paint([_run('MMMM', color: 0, thickness: 3, offset: 2)]);
      expect(clearLine, isEmpty, reason: 'transparent decoration color paints nothing');
      final (nested, _) = await _paint([
        _run('read ', color: null),
        _run('l k', thickness: 4, offset: 3),
        _run(' now', color: null),
      ]);
      expect(nested.single.$2 - nested.single.$1, 4, reason: 'nested link paints its own thick red line');
      final (wrapped, lines) = await _paint([_run('M M M M', thickness: 2, offset: 1)], width: 70);
      expect(wrapped, hasLength(2));
      expect(wrapped[1].$1, closeTo(lines[1] + 1, 1));
      final (right, _) = await _paint([_run('M M', thickness: 2, offset: 5)], direction: TextDirection.rtl, x: 190);
      expect(right, hasLength(1), reason: 'the line stands under the text at the right edge');
      final (hidden, _) = await _paint([_run('M M', thickness: 2, offset: 1, hidden: true)]);
      expect(hidden, isEmpty);
    });
  });
}
