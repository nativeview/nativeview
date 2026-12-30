// `NvFlutterParagraphMeasurer` (the runtime's paragraph measurer / hit-tester on Flutter) and the
// CSS `font-family` mapping shared by measurement and paint.
import 'dart:convert' show utf8;
import 'dart:typed_data';

import 'package:flutter/foundation.dart';
import 'package:flutter/painting.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/src/scene_style.dart';
import 'package:nativeview_flutter/src/scene_text_keys.dart' show nvLayoutInBox;
import 'package:nativeview_flutter/src/scene_text_measure.dart';
import 'package:nativeview_host/nativeview_host.dart';

const String _mono = '"JetBrains Mono", "Geist Mono", ui-monospace, "SF Mono", Menlo, Consolas, monospace';

TextRun _run(int off, int len, int node, {double size = 16, int weight = 400, int flags = 0}) => TextRun(
      textOff: off, textLen: len, nodeId: node, color: 0xFF000000, background: 0, fontSize: size,
      letterSpacing: 0, lineHeight: 0, fontFamilyOff: 0, fontFamilyLen: 0, fontWeight: weight,
      lineHeightUnit: lineHeightAuto, fontStyle: 0, textDecoration: 0, runFlags: flags);

NvMeasuredParagraph _paragraph(String text, List<TextRun> runs,
        {int maxLines = 0, int textAlign = NvTextAlign.start, int whiteSpace = NvWhiteSpace.normal}) =>
    NvMeasuredParagraph(
        text: Uint8List.fromList(utf8.encode(text)),
        fontFamilies: Uint8List(0),
        runs: runs,
        fontSettings: Uint32List(0),
        maxLines: maxLines,
        textAlign: textAlign,
        whiteSpace: whiteSpace);

/// One run per space-separated word of [text], node ids `100 + index`.
List<TextRun> _wordRuns(String text) {
  final runs = <TextRun>[];
  var at = 0;
  for (final (i, word) in text.split(' ').indexed) {
    final len = i == 0 ? word.length : word.length + 1;
    runs.add(_run(at, len, 100 + i));
    at += len;
  }
  return runs;
}

/// Glyph boxes of every word run of [text] painted the way `NvScenePainter._paintParagraph` paints
/// it: a `TextWidthBasis.parent` painter laid out by [nvLayoutInBox] in a [boxWidth]-wide box.
List<(int, Rect)> _paintedRuns(String text, TextAlign align, double boxWidth, {int whiteSpace = NvWhiteSpace.normal}) {
  final runs = _wordRuns(text);
  final painter = TextPainter(
    text: TextSpan(children: [
      for (final r in runs)
        TextSpan(
            text: text.substring(r.textOff, r.textOff + r.textLen),
            style: const TextStyle(fontSize: 16, fontWeight: FontWeight.w400, color: Color(0xFF000000))),
    ]),
    textAlign: align,
    textDirection: TextDirection.ltr,
  );
  addTearDown(painter.dispose);
  nvLayoutInBox(painter, boxWidth, 1.0, whiteSpace: whiteSpace);
  return [
    for (final r in runs)
      for (final b in painter.getBoxesForSelection(TextSelection(baseOffset: r.textOff, extentOffset: r.textOff + r.textLen)))
        if (b.right - b.left > 0) (r.nodeId, b.toRect()),
  ];
}

void _families(String? css, String? family, List<String>? fallback, {String? reason}) {
  final (f, fb) = nvFlutterFontFamilies(css);
  expect(f, family, reason: reason);
  expect(fb, fallback, reason: reason);
}

void main() {
  test('font-family resolution never serves another target platform\'s cached list', () {
    addTearDown(() => debugDefaultTargetPlatformOverride = null);
    for (var pass = 0; pass < 2; pass++) {
      debugDefaultTargetPlatformOverride = TargetPlatform.macOS;
      _families('monospace', 'Menlo', null);
      _families('serif', 'Times New Roman', null);
      debugDefaultTargetPlatformOverride = TargetPlatform.android;
      _families('monospace', 'monospace', null, reason: 'pass $pass: Android after macOS');
      _families('serif', 'serif', null);
      debugDefaultTargetPlatformOverride = TargetPlatform.windows;
      _families('monospace', 'Consolas', null, reason: 'pass $pass: Windows after Android');
      _families('cursive', 'Comic Sans MS', null);
      debugDefaultTargetPlatformOverride = TargetPlatform.iOS;
      _families('Fira Code, monospace', 'Fira Code', ['Menlo']);
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      _families('Fira Code, monospace', 'Fira Code', ['monospace'], reason: 'pass $pass: Linux after iOS');
    }
  });

  test('CSS font-family lists map to Flutter family + ordered fallbacks per platform', () {
    addTearDown(() => debugDefaultTargetPlatformOverride = null);
    debugDefaultTargetPlatformOverride = TargetPlatform.macOS;
    _families(_mono, 'JetBrains Mono', ['Geist Mono', 'Menlo']);
    debugDefaultTargetPlatformOverride = TargetPlatform.android;
    _families('Inter, sans-serif, monospace', 'Inter', null, reason: 'sans-serif ends on the default UI font');
    _families('Fira Code, monospace', 'Fira Code', ['monospace']);
    _families('"serif", Georgia', 'serif', ['Georgia'], reason: 'quoted keywords are names');
    debugDefaultTargetPlatformOverride = TargetPlatform.windows;
    _families('ui-monospace', 'Consolas', null);
    _families('system-ui', null, null);
    _families('', null, null);
    _families(null, null, null);
  });

  test('measures with the painted TextPainter: longest line, wrapped height, max lines', () {
    final m = NvFlutterParagraphMeasurer(devicePixelRatio: () => 2.0);
    addTearDown(m.trim);
    final p = _paragraph('Hello bold world', [_run(0, 6, 11), _run(6, 4, 12, weight: 700), _run(10, 6, 13)]);
    final reference = TextPainter(
      text: const TextSpan(children: [
        TextSpan(text: 'Hello ', style: TextStyle(fontSize: 16, fontWeight: FontWeight.w400, color: Color(0xFF000000))),
        TextSpan(text: 'bold', style: TextStyle(fontSize: 16, fontWeight: FontWeight.w700, color: Color(0xFF000000))),
        TextSpan(text: ' world', style: TextStyle(fontSize: 16, fontWeight: FontWeight.w400, color: Color(0xFF000000))),
      ]),
      textDirection: TextDirection.ltr,
    )..layout();
    addTearDown(reference.dispose);
    final one = m.measure(p, double.infinity)!;
    expect(one.width, reference.width);
    expect(one.height, reference.height);
    final wrapped = m.measure(p, one.width / 2)!;
    expect(wrapped.width, lessThanOrEqualTo(one.width / 2), reason: 'longest wrapped line, not the max width');
    expect(wrapped.height, greaterThan(one.height));
    final clamped = m.measure(_paragraph('Hello bold world', [_run(0, 16, 1)], maxLines: 1), one.width / 2)!;
    expect(clamped.height, one.height, reason: 'max_lines caps the measured height');
    expect(m.measure(_paragraph('', const []), double.infinity), isNull);
    expect(m.measure(_paragraph('x', [_run(0, 1, 1, size: 0)]), double.infinity), isNull);
  });

  test('rejects invalid text sizes without treating zero-width placeholders as text', () {
    final m = NvFlutterParagraphMeasurer(devicePixelRatio: () => 1.0);
    addTearDown(m.trim);
    for (final size in [0.0, -1.0, double.nan, double.infinity, double.negativeInfinity]) {
      final p = _paragraph('ab', [_run(0, 1, 21), _run(1, 1, 22, size: size)]);
      expect(m.measure(p, 100), isNull, reason: 'invalid size $size');
      expect(m.hitTest(p, 100, 1, 1), 0);
      expect(m.layoutPlaceholders(p, 100), isNull);
    }
    expect(m.cachedParagraphs, 0);
    final empty = _paragraph('', [_run(0, 0, 23, size: 0, flags: textRunFlagPlaceholder)]);
    expect(m.layoutPlaceholders(empty, 100)!.$2.single.width, 0);
  });

  test('reused glyphs and placeholder boxes belong to the current paragraph', () {
    final m = NvFlutterParagraphMeasurer(devicePixelRatio: () => 1.0);
    addTearDown(m.trim);
    for (final id in [21, 31, 21]) {
      final p = _paragraph('abc', [
        _run(0, 0, 1),
        _run(0, 3, id),
        _run(3, 0, id + 1, flags: textRunFlagPlaceholder),
      ]);
      final size = m.measure(p, 100)!;
      expect(m.hitTest(p, 100, 2, size.height / 2), id);
      expect(m.layoutPlaceholders(p, 100)!.$2.single.nodeId, id + 1);
    }
    expect(m.cachedParagraphs, 1, reason: 'ownership does not affect shaping');
  });

  test('hit-tests the run under a point, skipping hidden runs and empty space', () {
    final m = NvFlutterParagraphMeasurer(devicePixelRatio: () => 1.0);
    addTearDown(m.trim);
    final p = _paragraph('abc def ghi', [
      _run(0, 4, 21),
      _run(4, 4, 22, flags: textRunFlagHidden),
      _run(8, 3, 23),
    ]);
    final size = m.measure(p, double.infinity)!;
    final y = size.height / 2;
    expect(m.hitTest(p, size.width, 2, y), 21);
    expect(m.hitTest(p, size.width, size.width / 2, y), 0, reason: 'hidden run never hits');
    expect(m.hitTest(p, size.width, size.width - 2, y), 23);
    expect(m.hitTest(p, size.width + 200, size.width + 100, y), 0, reason: 'trailing space');
    expect(m.hitTest(p, size.width, 2, size.height + 5), 0, reason: 'below the last line');
  });

  for (final (name, align, flutterAlign) in [
    ('center', NvTextAlign.center, TextAlign.center),
    ('right', NvTextAlign.right, TextAlign.right),
    ('end', NvTextAlign.end, TextAlign.end),
  ]) {
    test('$name-aligned wrapped paragraphs hit-test the glyphs where they are painted', () {
      final m = NvFlutterParagraphMeasurer(devicePixelRatio: () => 1.0);
      addTearDown(m.trim);
      const text = 'alpha be gamma delta epsilon zeta eta theta';
      final p = _paragraph(text, _wordRuns(text), textAlign: align);
      final one = m.measure(p, double.infinity)!;
      final boxWidth = (one.width * 0.45).roundToDouble();
      final wrapped = m.measure(p, boxWidth)!;
      expect(wrapped.height, greaterThan(one.height * 2), reason: 'three or more lines');
      expect(wrapped.width, lessThan(boxWidth), reason: 'lines leave slack, so alignment moves them');
      final painted = _paintedRuns(text, flutterAlign, boxWidth);
      expect(painted.map((e) => e.$1).toSet().length, 8);
      for (final (node, rect) in painted) {
        expect(m.hitTest(p, boxWidth, rect.center.dx, rect.center.dy), node, reason: 'run $node at ${rect.center}');
      }
      // The slack left of every aligned line is empty space, never the line's first word.
      for (final (_, rect) in painted.where((e) => e.$2.left > 4)) {
        expect(m.hitTest(p, boxWidth, 1, rect.center.dy), 0, reason: 'left of an aligned line');
      }
    });
  }

  test('a short centered / right-aligned line sits inside its wide box, not at its origin', () {
    final m = NvFlutterParagraphMeasurer(devicePixelRatio: () => 1.0);
    addTearDown(m.trim);
    final center = _paragraph('hi', [_run(0, 2, 7)], textAlign: NvTextAlign.center);
    final right = _paragraph('hi', [_run(0, 2, 8)], textAlign: NvTextAlign.right);
    final w = m.measure(center, double.infinity)!.width;
    const box = 300.0;
    expect(m.hitTest(center, box, box / 2, 8), 7);
    expect(m.hitTest(center, box, 2, 8), 0);
    expect(m.hitTest(right, box, box - w / 2, 8), 8);
    expect(m.hitTest(right, box, w / 2, 8), 0);
  });

  for (final (name, whiteSpace) in [('nowrap', NvWhiteSpace.noWrap), ('pre', NvWhiteSpace.pre)]) {
    test('white-space: $name hit-tests one unwrapped line overflowing a narrow box', () {
      final m = NvFlutterParagraphMeasurer(devicePixelRatio: () => 1.0);
      addTearDown(m.trim);
      const text = 'aaa bbb ccc ddd';
      final runs = _wordRuns(text);
      final p = _paragraph(text, runs, whiteSpace: whiteSpace);
      final normal = _paragraph(text, runs);
      final one = m.measure(p, double.infinity)!;
      final box = one.width / 3;
      final y = one.height / 2;
      expect(m.hitTest(p, box, one.width - 2, y), 103, reason: 'last word stays on line one past the box');
      expect(m.hitTest(p, box, 2, one.height * 1.5), 0, reason: 'no second line');
      expect(m.hitTest(normal, box, one.width - 2, y), 0, reason: 'normal wraps the last word away');
      expect(m.hitTest(normal, box, 2, one.height * 1.5), isNot(0));
      final painted = _paintedRuns(text, TextAlign.start, box, whiteSpace: whiteSpace);
      expect(painted.map((e) => e.$2.top).toSet(), {0.0}, reason: 'painted on one line too');
      for (final (node, rect) in painted) {
        expect(m.hitTest(p, box, rect.center.dx, rect.center.dy), node);
      }
    });
  }
}
