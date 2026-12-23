import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_shader_flutter/nativeview_shader_flutter.dart';

void main() {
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
