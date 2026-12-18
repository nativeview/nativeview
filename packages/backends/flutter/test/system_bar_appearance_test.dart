// System bar appearance (`color_scheme` scene fact -> `AnnotatedRegion<SystemUiOverlayStyle>`).
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/live_runtime.dart';

SystemUiOverlayStyle _overlayStyleOf(WidgetTester tester) =>
    tester.widget<AnnotatedRegion<SystemUiOverlayStyle>>(find.byType(AnnotatedRegion<SystemUiOverlayStyle>)).value;

void main() {
  late NvCanvasController c;

  setUp(() {
    c = openKitchenSink();
  });

  tearDown(() {
    if (!c.isDisposed) {
      c.dispose();
    }
  });

  testWidgets('AnnotatedRegion<SystemUiOverlayStyle> tracks controller.colorScheme and platform brightness', (
    tester,
  ) async {
    Future<void> pumpWithBrightness(Brightness brightness) async {
      await tester.pumpWidget(
        MediaQuery(
          data: MediaQueryData(platformBrightness: brightness),
          child: liveHost(c),
        ),
      );
      await settle(tester, c);
    }

    await pumpWithBrightness(Brightness.light);
    // When colorScheme is NONE, follows platformBrightness (light -> dark icons).
    final scheme = c.colorScheme as ValueNotifier<int>;
    scheme.value = nvColorSchemeNone;
    await tester.pump();
    expect(_overlayStyleOf(tester), SystemUiOverlayStyle.dark);

    // Explicit dark scheme -> light icons even in light OS mode.
    scheme.value = nvColorSchemeDark;
    await tester.pump();
    expect(_overlayStyleOf(tester), SystemUiOverlayStyle.light);

    // Explicit light scheme -> dark icons even in dark OS mode.
    await pumpWithBrightness(Brightness.dark);
    scheme.value = nvColorSchemeLight;
    await tester.pump();
    expect(_overlayStyleOf(tester), SystemUiOverlayStyle.dark);

    // Back to NONE in dark OS mode -> light icons.
    scheme.value = nvColorSchemeNone;
    await tester.pump();
    expect(_overlayStyleOf(tester), SystemUiOverlayStyle.light);
  });
}
