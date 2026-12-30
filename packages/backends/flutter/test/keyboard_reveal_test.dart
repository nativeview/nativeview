// Keyboard focus reveal and restoration with the in-memory Flutter canvas controller.
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/support.dart';

void main() {
  group('Flutter KeyboardMode focused-node scroll reveal', () {
    test('resolveKeyboardRevealLimit and computeKeyboardRevealDelta match core ABI semantics', () {
      expect(resolveKeyboardRevealLimit(800, 300, visible: true, osAdjustsResize: false),
          closeTo(800.0 - 300.0 - nvKeyboardRevealMarginPx, 1e-4));
      expect(resolveKeyboardRevealLimit(500, 300, visible: true, osAdjustsResize: true),
          closeTo(500.0 - nvKeyboardRevealMarginPx, 1e-4));
      expect(resolveKeyboardRevealLimit(800, 300, visible: false, osAdjustsResize: false), isNull);
      expect(resolveKeyboardRevealLimit(200, 300, visible: true, osAdjustsResize: false), 0.0);
      expect(resolveKeyboardRevealLimit(double.nan, 300, visible: true, osAdjustsResize: false), isNull);

      expect(computeKeyboardRevealDelta(10, 50, 0, 100), 0.0);
      expect(computeKeyboardRevealDelta(90, 130, 0, 100), 30.0);
      expect(computeKeyboardRevealDelta(-40, -10, 0, 100), -40.0);
      expect(computeKeyboardRevealDelta(60, 300, 0, 100), 60.0);
      expect(computeKeyboardRevealDelta(double.nan, 10, 0, 100), 0.0);
    });

    testWidgets('scrolls focused node on show, resize, rapid focus switch, clamps to maxY, and restores on dismiss',
        (tester) async {
      const window = Size(400, 800);
      tester.view.physicalSize = window;
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      var scrollY = 0.0;
      late int scrollerId;
      late int fieldA;
      late int fieldB;
      SceneReader buildScene() {
        final b = SceneBuilder();
        final root = b.node(const Rect.fromLTWH(0, 0, 400, 800));
        final sc = b.node(const Rect.fromLTWH(0, 0, 400, 800), parent: root);
        b.bits(scrollShape, sc, ScrollTable.axes, NvScrollAxes.vertical);
        b.node(const Rect.fromLTWH(0, 0, 400, 1200), parent: sc); // content height = 1200 (maxY = 400)
        final a = b.node(const Rect.fromLTWH(20, 620, 360, 44), parent: sc); // bottom = 664
        final fB = b.node(const Rect.fromLTWH(20, 1080, 360, 44), parent: sc); // bottom = 1124 -> clamped to maxY=400
        b.scrollOffset(sc, 0, scrollY);
        final r = b.build();
        scrollerId = r.nodeId(sc);
        fieldA = r.nodeId(a);
        fieldB = r.nodeId(fB);
        return r;
      }

      final ctrl = FakeNvCanvasController(buildScene());
      ctrl.attachHostEventSinkForTesting(
        (_, __, ___) {},
        scrollBy: (id, dx, dy) {
          expect(id, scrollerId);
          expect(dx, 0.0);
          scrollY = (scrollY + dy).clamp(0.0, 400.0);
          ctrl.publish(buildScene(), notify: false);
          return (0.0, scrollY);
        },
      );
      addTearDown(ctrl.dispose);

      final insets = ValueNotifier<EdgeInsets>(EdgeInsets.zero);
      addTearDown(insets.dispose);

      await tester.pumpWidget(
        ValueListenableBuilder<EdgeInsets>(
          valueListenable: insets,
          builder: (_, viewInsets, __) => MediaQuery(
            data: MediaQueryData(size: window, devicePixelRatio: 1.0, viewInsets: viewInsets),
            child: Directionality(
              textDirection: TextDirection.ltr,
              child: Align(
                alignment: Alignment.topLeft,
                child: SizedBox.fromSize(size: window, child: NvCanvasView(controller: ctrl)),
              ),
            ),
          ),
        ),
      );
      await tester.pump();
      expect(scrollY, 0.0);

      // Focus fieldA (y=620..664), then open 300pt overlaying keyboard -> limit = 800 - 300 - 8 = 492 -> dy = 664 - 492 = 172.
      ctrl.reportFocus(fieldA, focused: true);
      await tester.pump();
      insets.value = const EdgeInsets.only(bottom: 300);
      await tester.pump();
      expect(scrollY, closeTo(172.0, 1e-3), reason: 'keyboard show reveals fieldA above keyboard + 8px margin');

      // Keyboard resizes taller (300 -> 360) -> limit = 432 -> fieldA bottom is 492 -> additional +60 -> scrollY = 232.
      insets.value = const EdgeInsets.only(bottom: 360);
      await tester.pump();
      expect(scrollY, closeTo(232.0, 1e-3), reason: 'keyboard resize grows reveal offset cleanly');

      // Rapid focus switch to fieldB (y=1080..1124) while keyboard is open -> clamped strictly to maxY = 400.
      ctrl.reportFocus(fieldB, focused: true);
      await tester.pump();
      expect(scrollY, closeTo(400.0, 1e-3), reason: 'rapid focus switch clamps to scroll maxY without over-scrolling');

      // Dismiss keyboard -> cleanly restores original pre-keyboard scrollY = 0.0!
      insets.value = EdgeInsets.zero;
      await tester.pump();
      expect(scrollY, closeTo(0.0, 1e-3), reason: 'keyboard dismiss restores original scroll offset');

      // Manual user scroll while keyboard is open is preserved on dismiss (no jarring snap-back).
      ctrl.reportFocus(fieldA, focused: true);
      insets.value = const EdgeInsets.only(bottom: 300);
      await tester.pump();
      expect(scrollY, closeTo(172.0, 1e-3));
      scrollY = 250.0;
      ctrl.publish(buildScene(), notify: false);
      insets.value = EdgeInsets.zero;
      await tester.pump();
      expect(scrollY, closeTo(250.0, 1e-3), reason: 'manual scroll during open keyboard is respected on dismiss');
    });

    test('OS_ADJUSTS_RESIZE reveals focused field below resized surface limit and restores on dismiss', () {
      var scrollY = 0.0;
      late int scrollerId;
      late int fieldA;
      SceneReader buildScene() {
        final b = SceneBuilder();
        final root = b.node(const Rect.fromLTWH(0, 0, 400, 500)); // already resized above 300px IME
        final sc = b.node(const Rect.fromLTWH(0, 0, 400, 500), parent: root);
        b.bits(scrollShape, sc, ScrollTable.axes, NvScrollAxes.vertical);
        b.node(const Rect.fromLTWH(0, 0, 400, 1200), parent: sc);
        final a = b.node(const Rect.fromLTWH(20, 620, 360, 44), parent: sc); // bottom=664 > 500-8=492
        b.scrollOffset(sc, 0, scrollY);
        final r = b.build();
        scrollerId = r.nodeId(sc);
        fieldA = r.nodeId(a);
        return r;
      }

      final ctrl = FakeNvCanvasController(buildScene());
      ctrl.attachHostEventSinkForTesting(
        (_, __, ___) {},
        scrollBy: (id, dx, dy) {
          expect(id, scrollerId);
          scrollY = (scrollY + dy).clamp(0.0, 700.0);
          ctrl.publish(buildScene(), notify: false);
          return (0.0, scrollY);
        },
      );
      ctrl.reportFocus(fieldA, focused: true);
      ctrl.reportKeyboardInsets(
        height: 300.0,
        flags: nvKeyboardInsetFlagVisible | nvKeyboardInsetFlagOsAdjustsResize,
        surfaceHeight: 500.0,
      );
      expect(scrollY, closeTo(172.0, 1e-3), reason: 'OS_ADJUSTS_RESIZE must reveal focused field below resized layout limit');
      ctrl.reportKeyboardInsets(height: 0.0, flags: 0, surfaceHeight: 800.0);
      expect(scrollY, closeTo(0.0, 1e-3), reason: 'dismiss after OS_ADJUSTS_RESIZE restores original scrollY');
      ctrl.dispose();
    });
  });
}
