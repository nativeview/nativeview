// Live `libnv_runtime` + Kitchen Sink Angular Drag & RotaryDial verification on Flutter:
// - Bounded £0–£100 savings dial: circular drag crossing ±180°, rubber-band overscroll & spring-back,
//   keyboard stepping, and zero parent-scroll hijacking inside Flutter's scrollable Motion section.
// - Unbounded inertial spinner: high-velocity flick across ±180°, inertial coasting frames after
//   release, detent ticks, and reduced-motion instant snap.
// - Optionally saves a real raster PNG when `NV_FLUTTER_ANGULAR_SHOT` is set.
import 'dart:io';
import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

import 'src/live_runtime.dart';

int _parseTotalDeg(String readout) {
  final m = RegExp(r'Total:\s*(-?\d+)°').firstMatch(readout);
  expect(m, isNotNull, reason: readout);
  return int.parse(m!.group(1)!);
}

int _parseTicks(String readout) {
  final m = RegExp(r'Ticks:\s*(\d+)').firstMatch(readout);
  expect(m, isNotNull, reason: readout);
  return int.parse(m!.group(1)!);
}

Future<TestGesture> _dragArc(
  WidgetTester tester,
  Rect dialRect,
  double startDeg,
  double endDeg, {
  required int steps,
  Duration stepDt = const Duration(milliseconds: 16),
  PointerDeviceKind kind = PointerDeviceKind.touch,
}) async {
  final r = dialRect.shortestSide * 0.38;
  Offset point(double deg) => dialRect.center + Offset.fromDirection(deg * math.pi / 180, r);

  // The runtime estimates velocity from OS timestamps. Test gestures default to zero.
  final gesture = await tester.createGesture(kind: kind);
  await gesture.down(point(startDeg), timeStamp: tester.binding.currentSystemFrameTimeStamp);
  for (var i = 1; i <= steps; i++) {
    await tester.pump(stepDt);
    final deg = startDeg + (endDeg - startDeg) * (i / steps);
    await gesture.moveTo(point(deg), timeStamp: tester.binding.currentSystemFrameTimeStamp);
  }
  await tester.pump(stepDt);
  return gesture;
}

void main() {
  testKitchenSink('Kitchen Sink AngularDrag & RotaryDial works live on Flutter', (tester, c) async {
    final key = await mountGallery(tester, c, const Size(1280, 960), section: 'motion', autofocus: true);
    expect(liveText(c, 'ks-angular-bounded-value'), '£35');
    final boundedRect = await revealInGallery(tester, c, 'ks-angular-bounded-dial');
    expect(boundedRect.width, greaterThan(120));
    Offset scroll() => c.withTree((t) => t.scrollShift(liveSlot(t, 'ks-main-scroll')));
    final before = scroll();
    // A mouse gives the dial the focus as it takes hold of it. The keys below need it.
    final g = await _dragArc(tester, boundedRect, 145, 455, steps: 20, kind: PointerDeviceKind.mouse);
    expect(scroll(), before, reason: 'angular drag keeps the parent scroller still');
    final overReadout = liveText(c, 'ks-angular-bounded-readout');
    expect(liveText(c, 'ks-angular-bounded-value'), '£100');
    expect(overReadout, contains('Overscroll: +'), reason: 'rubber-band active: $overReadout');

    // Release and step frames so spring-back clears overscroll.
    await g.up(timeStamp: tester.binding.currentSystemFrameTimeStamp);
    await settle(tester, c, frames: 60);
    final settledReadout = liveText(c, 'ks-angular-bounded-readout');
    expect(liveText(c, 'ks-angular-bounded-value'), '£100');
    expect(settledReadout, isNot(contains('Overscroll:')), reason: 'rebound settled: $settledReadout');

    for (final (key, value) in [
      (LogicalKeyboardKey.home, '£0'),
      (LogicalKeyboardKey.arrowRight, '£5'),
      (LogicalKeyboardKey.pageUp, '£25'),
    ]) {
      await tester.sendKeyEvent(key);
      await settle(tester, c);
      expect(liveText(c, 'ks-angular-bounded-value'), value);
    }

    Future<void> flick() async {
      final spinner = await revealInGallery(tester, c, 'ks-angular-spinner-dial');
      final start = scroll();
      const step = Duration(milliseconds: 12);
      final gesture = await _dragArc(tester, spinner, 140, 260, steps: 6, stepDt: step);
      await gesture.up(timeStamp: tester.binding.currentSystemFrameTimeStamp);
      await tester.pump(step);
      expect(scroll(), start);
    }

    await flick();
    final immediateReadout = liveText(c, 'ks-angular-spinner-readout');
    await settle(tester, c, frames: 60);
    final settledSpinner = liveText(c, 'ks-angular-spinner-readout');
    expect(
      _parseTotalDeg(settledSpinner),
      greaterThan(_parseTotalDeg(immediateReadout) + 20),
      reason: 'spinner coasted after release: $immediateReadout -> $settledSpinner',
    );
    expect(_parseTicks(settledSpinner), greaterThanOrEqualTo(6));

    await captureLive(tester, key, 'flutter-angular', path: Platform.environment['NV_FLUTTER_ANGULAR_SHOT']);

    await pressLive(tester, c, 'ks-angular-reduced-motion');
    await pressLive(tester, c, 'ks-angular-spinner-reset');
    await flick();
    final snapped = _parseTotalDeg(liveText(c, 'ks-angular-spinner-readout'));
    expect(snapped, greaterThan(0));
    await settle(tester, c, frames: 60);
    expect(_parseTotalDeg(liveText(c, 'ks-angular-spinner-readout')), snapped, reason: 'no reduced-motion coast');
    expect(c.lastError, isNull);
  });
}
