import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_shader_flutter/nativeview_shader_flutter.dart';

void main() {
  testWidgets('MediaQuery holds shader time and preserves a manual pause', (tester) async {
    final key = GlobalKey<NvShaderState>();
    Future<void> show(bool reduced, {bool paused = false}) => tester.pumpWidget(
      MediaQuery(
        data: MediaQueryData(disableAnimations: reduced),
        child: NvShader(key: key, animate: true, paused: paused, width: 8, height: 8),
      ),
    );
    await show(false);
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    await show(true);
    final state = key.currentState!;
    expect(state.isTickerActive, isFalse);
    final held = state.currentTimeS;
    expect(held, greaterThan(0));
    await tester.pump(const Duration(seconds: 20));
    await show(false, paused: true);
    expect(state.isTickerActive, isFalse);
    expect(state.currentTimeS, held);
    await show(false);
    expect(state.isTickerActive, isTrue);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 250));
    expect(state.currentTimeS, closeTo(held + 0.25, 1e-4));
  });

  testWidgets('standalone NvShader renders static preset at 0 Hz with zero NvCanvasController', (tester) async {
    final key = GlobalKey<NvShaderState>();
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: NvShader(
          key: key,
          preset: NvShaderPreset.meshGradient,
          timeS: 0.5,
          animate: false,
          cornerRadius: 16,
          width: 120,
          height: 80,
        ),
      ),
    );

    expect(key.currentState!.isTickerActive, isFalse);
    expect(key.currentState!.currentTimeS, closeTo(0.5, 1e-4));
    expect(find.byType(ClipRRect), findsOneWidget);
  });

  testWidgets('standalone NvShader starts Ticker only when animate && !paused', (tester) async {
    final key = GlobalKey<NvShaderState>();
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: NvShader(
          key: key,
          preset: NvShaderPreset.auroraGlow,
          animate: true,
          paused: false,
          width: 80,
          height: 80,
        ),
      ),
    );
    expect(key.currentState!.isTickerActive, isTrue);

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: NvShader(
          key: key,
          preset: NvShaderPreset.auroraGlow,
          animate: true,
          paused: true,
          width: 80,
          height: 80,
        ),
      ),
    );
    expect(key.currentState!.isTickerActive, isFalse);
  });
}
