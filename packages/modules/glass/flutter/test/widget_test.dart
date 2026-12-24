import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_glass_flutter/nativeview_glass_flutter.dart';

void main() {
  testWidgets('standalone NvGlass mounts Regular, Clear, Tinted, and Container with child', (tester) async {
    await tester.pumpWidget(
      const Directionality(
        textDirection: TextDirection.ltr,
        child: Column(
          children: <Widget>[
            NvGlass(
              variant: NvGlassVariant.regular,
              cornerRadius: 20,
              interactive: true,
              width: 140,
              height: 60,
              preloadShader: false,
              child: Center(child: Text('Regular')),
            ),
            NvGlass(
              variant: NvGlassVariant.clear,
              blurSigma: 6,
              cornerRadius: 12,
              width: 140,
              height: 60,
              preloadShader: false,
              child: Center(child: Text('Clear')),
            ),
            NvGlass(
              variant: NvGlassVariant.tinted,
              tint: Color(0x5438BDF8),
              cornerRadius: 16,
              width: 140,
              height: 60,
              preloadShader: false,
              child: Center(child: Text('Tinted')),
            ),
            NvGlass(
              variant: NvGlassVariant.container,
              mergeSpacing: 28,
              preloadShader: false,
              child: Text('Container'),
            ),
          ],
        ),
      ),
    );

    expect(find.text('Regular'), findsOneWidget);
    expect(find.text('Clear'), findsOneWidget);
    expect(find.text('Tinted'), findsOneWidget);
    expect(find.text('Container'), findsOneWidget);
    expect(find.byType(BackdropFilter), findsNWidgets(3));
  });

  testWidgets('NvGlass.props accepts prebuilt GlassProps with zero NvCanvasController', (tester) async {
    final props = GlassProps.fromOptions(
      variant: NvGlassVariant.tinted,
      tint: const Rgba(0x54F8BD38),
      cornerRadius: 24,
      interactive: true,
      refraction: 0.8,
      specular: 0.9,
    );
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: NvGlass.props(
          props: props,
          opacity: 0.85,
          width: 160,
          height: 80,
          preloadShader: false,
          child: const Text('FromProps'),
        ),
      ),
    );
    expect(find.text('FromProps'), findsOneWidget);
    expect(find.byType(Opacity), findsOneWidget);
    expect(find.byType(BackdropFilter), findsOneWidget);
  });
}
