// Live `libnv_runtime` + Kitchen Sink animation card through Flutter's `NvCanvasController`: the
// app's own motion hooks (`NV_IFACE_TICK_HOOKS`) play on this host. "Hide card" fades the
// `Presence` card out and removes it, "Play timeline" springs the bars' `MotionValue` scale (no
// store commit drives it), and "Spring puck" moves the puck.
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/live_runtime.dart';

bool _mounted(NvCanvasController c, String testId) => c.withTree((t) => slotByTestId(t, testId) != 0);

/// Published `Transform` channel [field] of [testId] (`fallback` without a row).
double _transform(NvCanvasController c, String testId, FieldSpec field, double fallback) => c.withTree((t) {
      final slot = liveSlot(t, testId);
      final table = t.s.findTable(TransformTable.key);
      final row = t.s.rowOf(table, slot);
      return row >= 0 ? table!.f32(row, field) : fallback;
    });

void main() {
  testKitchenSink('Kitchen Sink animation card plays presence, timeline and spring on libnv_runtime', (tester, c) async {
    await mountGallery(tester, c, const Size(1280, 2400), section: 'motion');
    expect(_mounted(c, 'ks-animation-card'), isTrue);

    // Presence: the card fades out, then unmounts.
    expect(_mounted(c, 'ks-anim-presence-card'), isTrue);
    await pressLive(tester, c, 'ks-anim-presence-toggle', frames: 1);
    await settle(tester, c, frames: 4);
    expect(_mounted(c, 'ks-anim-presence-card'), isTrue, reason: 'still exiting after 80 ms');
    await settle(tester, c, frames: 40);
    expect(_mounted(c, 'ks-anim-presence-card'), isFalse, reason: 'exit settled and the card unmounted');
    await pressLive(tester, c, 'ks-anim-presence-toggle', frames: 1);
    await settle(tester, c, frames: 10);
    expect(_mounted(c, 'ks-anim-presence-card'), isTrue, reason: 'shown again');

    // Timeline: the bars' scale animates away from rest and back.
    final rest = _transform(c, 'ks-anim-bar-0', TransformTable.scaleY, 1.0);
    await pressLive(tester, c, 'ks-anim-timeline', frames: 1);
    var peak = rest;
    for (var i = 0; i < 40; i++) {
      await settle(tester, c, frames: 1);
      final s = _transform(c, 'ks-anim-bar-0', TransformTable.scaleY, 1.0);
      if ((s - rest).abs() > (peak - rest).abs()) peak = s;
    }
    expect((peak - rest).abs(), greaterThan(0.1), reason: 'bar 0 scaled from $rest (peak $peak)');
    await settle(tester, c, frames: 120);
    expect(_transform(c, 'ks-anim-bar-0', TransformTable.scaleY, 1.0), closeTo(rest, 0.01));

    // Spring puck: translate_x springs toward 192.
    expect(_transform(c, 'ks-anim-puck', TransformTable.translateX, 0.0), closeTo(0.0, 0.01));
    await pressLive(tester, c, 'ks-anim-spring', frames: 1);
    await settle(tester, c, frames: 90);
    expect(_transform(c, 'ks-anim-puck', TransformTable.translateX, 0.0), closeTo(192.0, 1.0));
    expect(c.lastError, isNull);
  });
}
