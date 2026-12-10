// Live `libnv_runtime` + Kitchen Sink animation card through Flutter's `NvCanvasController`: the
// app's own motion hooks (`NV_IFACE_TICK_HOOKS`) play on this host. "Hide card" fades the
// `Presence` card out and removes it, "Play timeline" springs the bars' `MotionValue` scale (no
// store commit drives it), and "Spring puck" moves the puck.
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/live_runtime.dart';

int _slotByTestId(NvSceneTree t, String testId) {
  final table = t.s.findTable(DebugIdTable.key);
  for (var i = 1; i < t.s.nodeCapacity; i++) {
    if (!t.s.isLive(i)) continue;
    final r = t.s.rowOf(table, i);
    if (r >= 0 && t.s.str(table!, r, DebugIdTable.testId) == testId) return i;
  }
  return 0;
}

bool _mounted(NvCanvasController c, String testId) => c.withTree((t) => _slotByTestId(t, testId) != 0);

/// Published `Transform` channel [field] of [testId] (`fallback` without a row).
double _transform(NvCanvasController c, String testId, FieldSpec field, double fallback) => c.withTree((t) {
      final slot = _slotByTestId(t, testId);
      expect(slot, isNot(0), reason: '$testId must be mounted');
      final table = t.s.findTable(TransformTable.key);
      final row = t.s.rowOf(table, slot);
      return row >= 0 ? table!.f32(row, field) : fallback;
    });

Future<void> _press(WidgetTester tester, NvCanvasController c, String testId) async {
  final id = c.withTree((t) {
    final slot = _slotByTestId(t, testId);
    expect(slot, isNot(0), reason: '$testId must be mounted');
    return t.s.nodeId(slot);
  });
  c.dispatch([RuntimeEvent.press(id, 1.0, 1.0, timestampUs: 1_000_000)]);
  await tester.pump(const Duration(milliseconds: 16));
}

Future<void> _frames(WidgetTester tester, int n) async {
  for (var i = 0; i < n; i++) {
    await tester.pump(const Duration(milliseconds: 16));
  }
}

void main() {
  late NvCanvasController c;

  setUp(() => c = openKitchenSink());

  tearDown(() {
    if (!c.isDisposed) c.dispose();
  });

  testWidgets('Kitchen Sink animation card plays presence, timeline and spring on libnv_runtime', (tester) async {
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Align(
          alignment: Alignment.topLeft,
          child: SizedBox.fromSize(size: const Size(1280, 2400), child: NvCanvasView(controller: c)),
        ),
      ),
    );
    await settle(tester, c);
    expect(c.setProps({'section': 'motion'}), isTrue);
    await _frames(tester, 30);
    expect(_mounted(c, 'ks-animation-card'), isTrue);

    // Presence: the card fades out, then unmounts.
    expect(_mounted(c, 'ks-anim-presence-card'), isTrue);
    await _press(tester, c, 'ks-anim-presence-toggle');
    await _frames(tester, 4);
    expect(_mounted(c, 'ks-anim-presence-card'), isTrue, reason: 'still exiting after 80 ms');
    await _frames(tester, 40);
    expect(_mounted(c, 'ks-anim-presence-card'), isFalse, reason: 'exit settled and the card unmounted');
    await _press(tester, c, 'ks-anim-presence-toggle');
    await _frames(tester, 10);
    expect(_mounted(c, 'ks-anim-presence-card'), isTrue, reason: 'shown again');

    // Timeline: the bars' scale animates away from rest and back.
    final rest = _transform(c, 'ks-anim-bar-0', TransformTable.scaleY, 1.0);
    await _press(tester, c, 'ks-anim-timeline');
    var peak = rest;
    for (var i = 0; i < 40; i++) {
      await _frames(tester, 1);
      final s = _transform(c, 'ks-anim-bar-0', TransformTable.scaleY, 1.0);
      if ((s - rest).abs() > (peak - rest).abs()) peak = s;
    }
    expect((peak - rest).abs(), greaterThan(0.1), reason: 'bar 0 scaled from $rest (peak $peak)');
    await _frames(tester, 120);
    expect(_transform(c, 'ks-anim-bar-0', TransformTable.scaleY, 1.0), closeTo(rest, 0.01));

    // Spring puck: translate_x springs toward 192.
    expect(_transform(c, 'ks-anim-puck', TransformTable.translateX, 0.0), closeTo(0.0, 0.01));
    await _press(tester, c, 'ks-anim-spring');
    await _frames(tester, 90);
    expect(_transform(c, 'ks-anim-puck', TransformTable.translateX, 0.0), closeTo(192.0, 1.0));
    expect(c.lastError, isNull);
    // The card's `animate-spin` / pulse tiles loop forever: stop the frame loop before teardown.
    await tester.pumpWidget(const SizedBox());
    c.dispose();
  });
}
