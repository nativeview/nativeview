import 'dart:math' as math;

import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter/src/canvas_trackpad.dart';

/// `(kind, phase, delta)` of [events].
List<(NvInteractionEvent?, NvTrackpadPhase?, double)> _samples(List<RuntimeEvent> events) => [
      for (final e in events) (e.interaction, e.trackpadPhase, e.delta),
    ];

void main() {
  group('NvPanZoomPinch', () {
    test('turns cumulative scale into per-sample multipliers that compose back', () {
      final pinch = NvPanZoomPinch();
      expect(pinch.update(1, 2, 1, 0), isEmpty, reason: 'no change yet: nothing begins');
      final a = pinch.update(1, 2, 1.5, 0, modifiers: nvEventFlagModCtrl, timestampUs: 7);
      final b = pinch.update(3, 4, 3, 0);
      final c = pinch.update(3, 4, 0.75, 0);
      expect(_samples(a), [(NvInteractionEvent.magnify, NvTrackpadPhase.began, 1.5)]);
      expect(_samples(b), [(NvInteractionEvent.magnify, NvTrackpadPhase.changed, 2)]);
      expect(_samples(c), [(NvInteractionEvent.magnify, NvTrackpadPhase.changed, 0.25)]);
      expect(a.single.x, 1);
      expect(a.single.y, 2);
      expect(a.single.flags & nvEventFlagModCtrl, nvEventFlagModCtrl);
      expect(a.single.flags & nvEventFlagRawPointer, nvEventFlagRawPointer);
      expect(a.single.nodeId, 0, reason: 'untargeted: the core hit-tests the focal point');
      expect(a.single.timestampUs, 7);
      expect(a.single.delta * b.single.delta * c.single.delta, closeTo(0.75, 1e-6));
    });

    test('turns cumulative clockwise rotation into per-sample deltas', () {
      final pinch = NvPanZoomPinch();
      final a = pinch.update(0, 0, 1, 0.5);
      final b = pinch.update(0, 0, 1, 0.25);
      final c = pinch.update(0, 0, 1, -math.pi);
      expect(_samples(a), [(NvInteractionEvent.rotate, NvTrackpadPhase.began, 0.5)]);
      expect(_samples(b), [(NvInteractionEvent.rotate, NvTrackpadPhase.changed, -0.25)]);
      expect(_samples(c), [(NvInteractionEvent.rotate, NvTrackpadPhase.changed, -0.25 - math.pi)]);
    });

    test('a two-finger scroll stays silent; a pinch never begins a rotation and vice versa', () {
      final pinch = NvPanZoomPinch();
      for (var i = 0; i < 4; i++) {
        expect(pinch.update(i.toDouble(), 0, 1, 0), isEmpty);
      }
      expect(pinch.active, isFalse);
      expect(pinch.end(0, 0), isEmpty);
      final both = pinch.update(0, 0, 2, 0.1);
      expect(both.map((e) => e.interaction), [NvInteractionEvent.magnify, NvInteractionEvent.rotate]);
      // After a kind began, an unchanged value still reports (`changed` with identity).
      expect(_samples(pinch.update(0, 0, 2, 0.1)), [
        (NvInteractionEvent.magnify, NvTrackpadPhase.changed, 1),
        (NvInteractionEvent.rotate, NvTrackpadPhase.changed, 0),
      ]);
    });

    test('zero, negative and non-finite values never divide by zero or reach ingress', () {
      final pinch = NvPanZoomPinch();
      expect(pinch.update(0, 0, 0, double.nan), isEmpty);
      expect(pinch.update(0, 0, -2, double.infinity), isEmpty);
      expect(pinch.update(0, 0, double.nan, 0), isEmpty);
      expect(pinch.active, isFalse);
      // The baseline survived: 2.0 is a 2x step from the initial 1.
      expect(_samples(pinch.update(0, 0, 2, 0)), [(NvInteractionEvent.magnify, NvTrackpadPhase.began, 2)]);
      expect(pinch.update(0, 0, 0, 0), isEmpty, reason: 'a zero scale is skipped, keeping the baseline');
      expect(_samples(pinch.update(0, 0, 4, 0)), [(NvInteractionEvent.magnify, NvTrackpadPhase.changed, 2)]);
      // A collapse far below the baseline clamps to the minimum multiplier instead of zero.
      expect(pinch.update(0, 0, 1e-12, 0).single.delta, closeTo(nvTrackpadMinScale, 1e-9));
      // A non-finite focal point is refused by `RuntimeEvent.magnifyRaw` without starting a kind.
      final fresh = NvPanZoomPinch();
      expect(fresh.update(double.nan, 0, 2, 0), isEmpty);
      expect(fresh.active, isFalse);
    });

    test('end closes only the begun kinds with identity samples and resets the baselines', () {
      final pinch = NvPanZoomPinch()..update(0, 0, 1, 0.3);
      expect(_samples(pinch.end(5, 6, timestampUs: 9)), [(NvInteractionEvent.rotate, NvTrackpadPhase.ended, 0)]);
      expect(pinch.active, isFalse);
      pinch.update(0, 0, 3, 0);
      final cancelled = pinch.end(1, 1, cancelled: true);
      expect(_samples(cancelled), [(NvInteractionEvent.magnify, NvTrackpadPhase.cancelled, 1)]);
      // The next stream measures from 1 / 0 again.
      expect(_samples(pinch.update(0, 0, 3, 0.2)), [
        (NvInteractionEvent.magnify, NvTrackpadPhase.began, 3),
        (NvInteractionEvent.rotate, NvTrackpadPhase.began, 0.2),
      ]);
    });

    test('a refused sample changes no state and a cancel reports the last focal point', () {
      final pinch = NvPanZoomPinch();
      expect(pinch.update(double.nan, 0, 2, 0.5), isEmpty, reason: 'non-finite focal point');
      expect(pinch.update(0, double.infinity, 2, 0.5), isEmpty);
      expect(pinch.active, isFalse);
      // The baselines survived: 2.0 / 0.5 are still full steps from 1 / 0.
      expect(_samples(pinch.update(7, 8, 2, 0.5)), [
        (NvInteractionEvent.magnify, NvTrackpadPhase.began, 2),
        (NvInteractionEvent.rotate, NvTrackpadPhase.began, 0.5),
      ]);
      // A ratio past f32 range is refused by `magnifyRaw` and keeps the scale baseline.
      expect(_samples(pinch.update(7, 8, 1e300, 0.5)), [(NvInteractionEvent.rotate, NvTrackpadPhase.changed, 0)]);
      expect(_samples(pinch.update(7, 8, 4, 0.5)), [
        (NvInteractionEvent.magnify, NvTrackpadPhase.changed, 2),
        (NvInteractionEvent.rotate, NvTrackpadPhase.changed, 0),
      ]);
      // A failed sample at a bad point does not move the remembered focal point.
      expect(pinch.update(double.nan, 1, 8, 1), isEmpty);
      final cancelled = pinch.cancel();
      expect(_samples(cancelled), [
        (NvInteractionEvent.magnify, NvTrackpadPhase.cancelled, 1),
        (NvInteractionEvent.rotate, NvTrackpadPhase.cancelled, 0),
      ]);
      expect(cancelled.every((e) => e.x == 7 && e.y == 8), isTrue);
      expect(pinch.active, isFalse);
      expect(pinch.end(double.nan, double.nan), isEmpty, reason: 'nothing left to end');
    });
  });
}
