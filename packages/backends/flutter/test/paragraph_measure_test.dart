// `NvFlutterParagraphMeasurer` (the runtime's paragraph measurer / hit-tester on Flutter) and the
// CSS `font-family` mapping shared by measurement and paint.
import 'dart:convert' show utf8;
import 'dart:typed_data';

import 'package:flutter/foundation.dart';
import 'package:flutter/painting.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/src/scene_style.dart';
import 'package:nativeview_flutter/src/scene_text_measure.dart';
import 'package:nativeview_host/nativeview_host.dart';

const String _mono = '"JetBrains Mono", "Geist Mono", ui-monospace, "SF Mono", Menlo, Consolas, monospace';

TextRun _run(int off, int len, int node, {double size = 16, int weight = 400, int flags = 0}) => TextRun(
      textOff: off, textLen: len, nodeId: node, color: 0xFF000000, background: 0, fontSize: size,
      letterSpacing: 0, lineHeight: 0, fontFamilyOff: 0, fontFamilyLen: 0, fontWeight: weight,
      lineHeightUnit: lineHeightAuto, fontStyle: 0, textDecoration: 0, verticalAlign: 0, runFlags: flags);

NvMeasuredParagraph _paragraph(String text, List<TextRun> runs, {int maxLines = 0}) => NvMeasuredParagraph(
    text: Uint8List.fromList(utf8.encode(text)),
    fontFamilies: Uint8List(0),
    runs: runs,
    variations: Uint32List(0),
    maxLines: maxLines);

void _families(String? css, String? family, List<String>? fallback, {String? reason}) {
  final (f, fb) = nvFlutterFontFamilies(css);
  expect(f, family, reason: reason);
  expect(fb, fallback, reason: reason);
}

void main() {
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
}
