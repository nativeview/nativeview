import 'package:flutter/scheduler.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/live_runtime.dart';

void main() {
  testWidgets('tickEx pacing handles NEXT_FRAME, AFTER_MS one-shot timer, and IDLE cancellation', (tester) async {
    final controller = openKitchenSink();
    addTearDown(() {
      if (!controller.isDisposed) {
        controller.dispose();
      }
    });

    await tester.pumpWidget(liveHost(controller));
    await settle(tester, controller);

    // Settled kitchen-sink surface settles into IDLE with no deferred timer.
    expect(controller.lastTickDemand, nvTickDemandIdle);
    expect(controller.hasDeferredTickTimer, isFalse);

    // AFTER_MS arms a cancellable one-shot Timer and fires a follow-up frame after delay.
    controller.applyTickDemand(nvTickDemandAfterMs, 50);
    expect(controller.lastTickDemand, nvTickDemandAfterMs);
    expect(controller.hasDeferredTickTimer, isTrue);

    // IDLE cancels the pending AFTER_MS timer (0% idle CPU).
    controller.applyTickDemand(nvTickDemandIdle, 0);
    expect(controller.lastTickDemand, nvTickDemandIdle);
    expect(controller.hasDeferredTickTimer, isFalse);

    // Re-arm AFTER_MS and let the one-shot timer fire and schedule a frame.
    controller.applyTickDemand(nvTickDemandAfterMs, 40);
    expect(controller.hasDeferredTickTimer, isTrue);
    await tester.pump(const Duration(milliseconds: 50));
    expect(controller.hasDeferredTickTimer, isFalse);

    // NEXT_FRAME cancels any deferred timer and schedules a frame callback on SchedulerBinding.
    controller.applyTickDemand(nvTickDemandAfterMs, 500);
    expect(controller.hasDeferredTickTimer, isTrue);
    controller.applyTickDemand(nvTickDemandNextFrame, 0);
    expect(controller.hasDeferredTickTimer, isFalse);
    expect(SchedulerBinding.instance.hasScheduledFrame, isTrue);
    await tester.pump(const Duration(milliseconds: 16));
    expect(controller.lastFrameDelta, lessThanOrEqualTo(NvCanvasController.maxFrameDelta));

    // Disposing while both a scheduled frame callback and deferred timer are armed cancels both cleanly.
    controller.applyTickDemand(nvTickDemandAfterMs, 50);
    expect(controller.hasDeferredTickTimer, isTrue);
    controller.scheduleTick();
    controller.dispose();
    expect(controller.hasDeferredTickTimer, isFalse);
    await tester.pump(const Duration(milliseconds: 80));
  });
}
