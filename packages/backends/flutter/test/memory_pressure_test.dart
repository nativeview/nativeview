import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/live_runtime.dart';

final class _RecordingTablePainter extends NvTablePainter {
  final List<NvMemoryPressureLevel> received = <NvMemoryPressureLevel>[];

  @override
  Key64 get tableKey => const Key64(0x5044, 0x0003);

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {}

  @override
  void onMemoryPressure(NvMemoryPressureLevel level) {
    received.add(level);
  }
}

void main() {
  testWidgets('NvCanvasView forwards didHaveMemoryPressure and lifecycle background to controller and table painters',
      (tester) async {
    final controller = openKitchenSink();
    addTearDown(() {
      if (!controller.isDisposed) {
        controller.dispose();
      }
    });
    final recorder = _RecordingTablePainter();

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 400,
          height: 300,
          child: NvCanvasView(
            controller: controller,
            tablePainters: <NvTablePainter>[recorder],
          ),
        ),
      ),
    );
    await settle(tester, controller);

    // Direct controller notification succeeds across the C ABI.
    final direct = controller.notifyMemoryPressure(NvMemoryPressureLevel.moderate);
    expect(direct, isNotNull);
    expect(direct!.participantsNotified, greaterThanOrEqualTo(0));

    // App lifecycle hidden -> paused coalesces to a single Background notification.
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.paused);
    // Resumed resets background latch without emitting pressure; next hidden emits again.
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
    // OS memory pressure forwards Critical.
    tester.binding.handleMemoryPressure();

    expect(
      recorder.received,
      <NvMemoryPressureLevel>[
        NvMemoryPressureLevel.background,
        NvMemoryPressureLevel.background,
        NvMemoryPressureLevel.critical,
      ],
    );

    // Unmounting removes WidgetsBindingObserver so later OS pressure signals are ignored.
    await tester.pumpWidget(const SizedBox.shrink());
    tester.binding.handleMemoryPressure();
    expect(recorder.received.length, 3);

    controller.dispose();
    expect(controller.notifyMemoryPressure(NvMemoryPressureLevel.critical), isNull);
  });

  testWidgets('NvCanvasController drops shaped measurer paragraphs on background / critical pressure only',
      (tester) async {
    final controller = openKitchenSink();
    addTearDown(controller.dispose);
    Future<int> laidOut(double width) async {
      // A new width re-runs runtime layout, which re-measures every paragraph through the measurer.
      await tester.pumpWidget(Directionality(
          textDirection: TextDirection.ltr,
          child: Center(child: SizedBox(width: width, height: 300, child: NvCanvasView(controller: controller)))));
      await settle(tester, controller);
      return controller.cachedParagraphCount;
    }

    final cached = await laidOut(400);
    expect(cached, greaterThan(0), reason: 'kitchen-sink text is shaped by the Flutter measurer');
    expect(controller.notifyMemoryPressure(NvMemoryPressureLevel.moderate), isNotNull);
    expect(controller.cachedParagraphCount, cached, reason: 'moderate pressure keeps shaped paragraphs');
    expect(controller.notifyMemoryPressure(NvMemoryPressureLevel.background), isNotNull);
    expect(controller.cachedParagraphCount, 0);
    expect(await laidOut(360), greaterThan(0), reason: 'layout after a trim reshapes into a fresh cache');
    expect(controller.notifyMemoryPressure(NvMemoryPressureLevel.critical), isNotNull);
    expect(controller.cachedParagraphCount, 0);
    await tester.pumpWidget(const SizedBox.shrink());
  });
}
