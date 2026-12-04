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

    // App lifecycle background/hidden forwards Background to table painters & runtime.
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.paused);
    // Resumed does not emit memory pressure.
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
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
}
