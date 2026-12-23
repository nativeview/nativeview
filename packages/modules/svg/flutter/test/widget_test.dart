import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_svg_flutter/nativeview_svg_flutter.dart';

import 'src/stream_builder.dart';

Uint8List _samplePictureBytes() {
  final b = SvgStreamBuilder(24.0, 24.0)
    ..rect(2.0, 2.0, 20.0, 20.0)
    ..paintPath(
      flags: nvSvgPaintFill | nvSvgPaintFillCurrentColor,
      fill: 0xFF000000,
    );
  return b.build();
}

void main() {
  testWidgets('NvSvg renders precompiled pictureBytes with tint, opacity, fit, and semantics', (tester) async {
    final bytes = _samplePictureBytes();

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Center(
          child: NvSvg(
            pictureBytes: bytes,
            width: 48,
            height: 48,
            fit: BoxFit.contain,
            tint: const Color(0xFF22C55E),
            opacity: 0.75,
            semanticsLabel: 'Check icon',
          ),
        ),
      ),
    );

    expect(find.byType(NvSvg), findsOneWidget);
    expect(find.byType(CustomPaint), findsOneWidget);
    expect(find.byType(Opacity), findsOneWidget);
    expect(find.bySemanticsLabel('Check icon'), findsOneWidget);
  });

  testWidgets('NvSvg.markup compiles once and caches across rebuilds with unchanged markup', (tester) async {
    final bytes = _samplePictureBytes();
    var compileCalls = 0;
    Uint8List compiler(String src) {
      compileCalls++;
      return bytes;
    }

    const svgA = '<svg viewBox="0 0 24 24"><rect x="2" y="2" width="20" height="20"/></svg>';
    const svgB = '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="10"/></svg>';

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: NvSvg.markup(
          markup: svgA,
          compileMarkup: compiler,
          width: 32,
          height: 32,
          tint: const Color(0xFF0000FF),
        ),
      ),
    );
    expect(compileCalls, equals(1));

    // Rebuilding with different tint/fit/opacity must NOT re-compile unchanged markup.
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: NvSvg.markup(
          markup: svgA,
          compileMarkup: compiler,
          width: 32,
          height: 32,
          fit: BoxFit.cover,
          tint: const Color(0xFFFF0000),
          opacity: 0.5,
        ),
      ),
    );
    expect(compileCalls, equals(1));

    // Changing markup triggers a re-compile.
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: NvSvg.markup(
          markup: svgB,
          compileMarkup: compiler,
          width: 32,
          height: 32,
        ),
      ),
    );
    expect(compileCalls, equals(2));
  });

  testWidgets('NvSvg handles invalid bytes and compiler errors gracefully', (tester) async {
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.rtl,
        child: Column(
          children: [
            NvSvg(
              pictureBytes: Uint8List.fromList([1, 2, 3]),
              width: 24,
              height: 24,
              mirrorDirectional: true,
            ),
            NvSvg.markup(
              markup: '<broken',
              compileMarkup: (_) => throw StateError('bad markup'),
              width: 24,
              height: 24,
              fit: BoxFit.fill,
            ),
          ],
        ),
      ),
    );

    expect(find.byType(NvSvg), findsNWidgets(2));
  });
}
