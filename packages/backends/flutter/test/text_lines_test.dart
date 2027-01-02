import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/painting.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/src/scene_text_keys.dart';
import 'package:nativeview_flutter/src/scene_text_lines.dart';
import 'package:nativeview_host/nativeview_host.dart';

const _red = 0xFF0000FF, _blue = 0xFFFF0000, _black = 0xFF000000, _white = 0xFFFFFFFF;

NvRunKey _run(String text,
        {int lines = NvTextDecoration.underline,
        int style = NvTextDecorationStyle.solid,
        int? color = _red,
        int textColor = _black,
        int background = 0,
        double? thickness,
        double? offset,
        bool hidden = false}) =>
    NvRunKey(text,
        color: textColor,
        background: background,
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

  testWidgets('shared fixture cases: inline bg z-order, underline-offset keeps line-through native, double hairline, BiDi',
      (tester) async {
    final raw = File('../../core/text/fixtures/text_lines_cases.tsv').readAsStringSync();
    final rows = [
      for (final line in raw.split('\n'))
        if (line.isNotEmpty && !line.startsWith('#')) line.split('\t')
    ];
    expect(rows.length, greaterThanOrEqualTo(9));

    await tester.runAsync(() async {
      for (final c in rows) {
        final id = c[0];
        if (id == 'offset_keeps_strike_double' || id == 'offset_keeps_strike_solid') {
          final style = c[5] == 'double' ? NvTextDecorationStyle.double : NvTextDecorationStyle.solid;
          const both = NvTextDecoration.underline | NvTextDecoration.lineThrough;
          final withOffset = _run('word', lines: both, style: style, color: _red, offset: 3);
          final spanStyle = (withOffset.toSpan() as TextSpan).style!;
          expect(spanStyle.decoration, TextDecoration.lineThrough,
              reason: '$id: underline offset must leave line-through on Flutter native TextDecoration');
          // Compare the strike-through rows between offset=auto and offset=3 (above baseline).
          final (autoPx, baselines, w, h) =
              await _renderPixels([_run('M M', lines: both, style: style, color: _red, textColor: 0)]);
          final (offPx, _, _, _) =
              await _renderPixels([_run('M M', lines: both, style: style, color: _red, textColor: 0, offset: 3)]);
          final baselineY = baselines[0].floor();
          List<int> strikeRows(List<int> px) => [
                for (var y = 0; y < baselineY; y++)
                  if ([for (var x = 0; x < w; x++) (y * w + x) * 4]
                          .where((at) => px[at] > 180 && px[at + 1] < 80 && px[at + 3] > 180)
                          .length >
                      6)
                    y
              ];
          expect(strikeRows(offPx), strikeRows(autoPx),
              reason: '$id: underline offset must not shift or restyle line-through');
        } else if (id == 'bg_z_order') {
          final (pixels, _, w, h) = await _renderPixels([
            _run('M M',
                lines: NvTextDecoration.underline,
                textColor: _white,
                background: _blue,
                color: _red,
                thickness: 4,
                offset: -6),
          ]);
          final redRows = [
            for (var y = 0; y < h; y++)
              if ([for (var x = 0; x < w; x++) (y * w + x) * 4]
                      .where((at) => pixels[at] > 180 && pixels[at + 1] < 80 && pixels[at + 2] < 80 && pixels[at + 3] > 180)
                      .length >
                  6)
                y
          ];
          expect(redRows, hasLength(4), reason: 'bg_z_order: red underline must be visible in glyph gap');
          final mid = redRows[redRows.length ~/ 2];
          var whitePx = 0, bluePx = 0;
          for (var x = 0; x < w; x++) {
            final at = (mid * w + x) * 4;
            if (pixels[at] > 180 && pixels[at + 1] > 180 && pixels[at + 2] > 180 && pixels[at + 3] > 180) whitePx++;
          }
          for (var i = 0; i < w * h * 4; i += 4) {
            if (pixels[i + 2] > 180 && pixels[i] < 80 && pixels[i + 1] < 80 && pixels[i + 3] > 180) bluePx++;
          }
          expect(bluePx, greaterThan(20), reason: 'bg_z_order: blue run background must paint behind underline');
          expect(whitePx, greaterThan(8), reason: 'bg_z_order: white glyphs must paint over red underline');
        } else if (id == 'double_zero_hairline') {
          final (two, _) = await _paint([_run('M M', style: NvTextDecorationStyle.double, thickness: 0, offset: 4)]);
          expect(two, hasLength(2), reason: 'double_zero_hairline at 1x must be two 1px bands');
          expect(two[1].$1 - two[0].$2, greaterThanOrEqualTo(1), reason: 'double_zero_hairline must leave a gap');
        } else if (id == 'bidi_single_rtl' || id == 'bidi_split_prefix') {
          final before = c[1], decorated = c[2], after = c[3];
          final runs = [
            if (before.isNotEmpty) _run(before, lines: 0, color: null),
            _run(decorated, thickness: 3, offset: 3),
            if (after.isNotEmpty) _run(after, lines: 0, color: null),
          ];
          final painter = nvParagraphPainter(runs, align: TextAlign.start, textDirection: TextDirection.ltr, maxLines: null)
            ..layout(minWidth: 260, maxWidth: 260);
          final boxes = painter
              .getBoxesForSelection(TextSelection(baseOffset: before.length, extentOffset: before.length + decorated.length))
              .where((b) => b.right > b.left)
              .toList();
          expect(boxes, hasLength(int.parse(c[11])), reason: '$id: expected ${c[11]} visual boxes, got $boxes');
        }
      }
    });
  });
}
