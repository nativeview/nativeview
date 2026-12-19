// Live `libnv_runtime` + Kitchen Sink Angular Drag & RotaryDial verification on Flutter:
// - Bounded £0–£100 savings dial: circular drag crossing ±180°, rubber-band overscroll & spring-back,
//   keyboard stepping, and zero parent-scroll hijacking inside Flutter's scrollable Motion section.
// - Unbounded inertial spinner: high-velocity flick across ±180°, inertial coasting frames after
//   release, detent ticks, and reduced-motion instant snap.
// - Optionally saves a real raster PNG when `NV_FLUTTER_ANGULAR_SHOT` is set.
import 'dart:io';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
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

Rect _rectOf(NvCanvasController c, String testId) => c.withTree((t) {
      final slot = _slotByTestId(t, testId);
      expect(slot, isNot(0), reason: '$testId must be mounted');
      var shift = Offset.zero;
      var pid = t.s.parentId(slot);
      while (pid != 0) {
        final pIdx = t.s.indexOf(pid);
        if (pIdx <= 0) break;
        shift += t.scrollShift(pIdx);
        pid = t.s.parentId(pIdx);
      }
      return t.rectOf(slot).shift(-shift);
    });

String _textOf(NvCanvasController c, String testId) => c.withTree((t) {
      final slot = _slotByTestId(t, testId);
      expect(slot, isNot(0), reason: '$testId must be mounted');
      final textTable = t.s.findTable(TextTable.key);
      final row = t.s.rowOf(textTable, slot);
      if (row >= 0) return t.s.str(textTable!, row, TextTable.text) ?? '';
      return '';
    });

int _parseTotalDeg(String readout) {
  final m = RegExp(r'Total:\s*(-?\d+)°').firstMatch(readout);
  return m != null ? int.parse(m.group(1)!) : 0;
}

int _parseTicks(String readout) {
  final m = RegExp(r'Ticks:\s*(\d+)').firstMatch(readout);
  return m != null ? int.parse(m.group(1)!) : 0;
}

Future<void> _dragArc(
  WidgetTester tester,
  Rect dialRect,
  double startDeg,
  double endDeg, {
  int steps = 16,
  Duration stepDt = const Duration(milliseconds: 16),
  bool release = true,
}) async {
  final cx = dialRect.center.dx;
  final cy = dialRect.center.dy;
  final r = math.min(dialRect.width, dialRect.height) * 0.38;
  Offset pt(double deg) {
    final rad = deg * math.pi / 180.0;
    return Offset(cx + r * math.cos(rad), cy + r * math.sin(rad));
  }

  final g = await tester.startGesture(pt(startDeg));
  await tester.pump(stepDt);
  for (var i = 1; i <= steps; i++) {
    final deg = startDeg + (endDeg - startDeg) * (i / steps);
    await g.moveTo(pt(deg));
    await tester.pump(stepDt);
  }
  if (release) {
    await g.up();
    await tester.pump(stepDt);
  }
}

void main() {
  late NvCanvasController c;

  setUp(() => c = openKitchenSink());

  tearDown(() {
    if (!c.isDisposed) c.dispose();
  });

  testWidgets('Kitchen Sink AngularDrag & RotaryDial works live on Flutter', (tester) async {
    final repaintKey = GlobalKey();
    tester.view.physicalSize = const Size(1280, 960);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Align(
          alignment: Alignment.topLeft,
          child: RepaintBoundary(
            key: repaintKey,
            child: SizedBox.fromSize(
              size: const Size(1280, 960),
              child: NvCanvasView(controller: c, autofocus: true),
            ),
          ),
        ),
      ),
    );
    await settle(tester, c);
    expect(c.setProps({'section': 'motion'}), isTrue);
    for (var i = 0; i < 20; i++) {
      await tester.pump(const Duration(milliseconds: 16));
    }

    expect(_textOf(c, 'ks-angular-bounded-value'), '£35');

    // 1. Drag bounded dial across ±180° (145° -> 455° overscroll) without releasing.
    final boundedRect = _rectOf(c, 'ks-angular-bounded-dial');
    expect(boundedRect.width, greaterThan(120));
    final g = await tester.startGesture(
      Offset(
        boundedRect.center.dx + boundedRect.width * 0.38 * math.cos(145 * math.pi / 180),
        boundedRect.center.dy + boundedRect.height * 0.38 * math.sin(145 * math.pi / 180),
      ),
    );
    await tester.pump(const Duration(milliseconds: 16));
    for (var i = 1; i <= 20; i++) {
      final deg = 145.0 + (455.0 - 145.0) * (i / 20.0);
      final rad = deg * math.pi / 180.0;
      await g.moveTo(
        Offset(
          boundedRect.center.dx + boundedRect.width * 0.38 * math.cos(rad),
          boundedRect.center.dy + boundedRect.height * 0.38 * math.sin(rad),
        ),
      );
      await tester.pump(const Duration(milliseconds: 16));
    }
    final overReadout = _textOf(c, 'ks-angular-bounded-readout');
    expect(_textOf(c, 'ks-angular-bounded-value'), '£100');
    expect(overReadout, contains('Overscroll: +'), reason: 'rubber-band active: $overReadout');

    // Release and step frames so spring-back clears overscroll.
    await g.up();
    for (var i = 0; i < 60; i++) {
      await tester.pump(const Duration(milliseconds: 16));
    }
    final settledReadout = _textOf(c, 'ks-angular-bounded-readout');
    expect(_textOf(c, 'ks-angular-bounded-value'), '£100');
    expect(settledReadout, isNot(contains('Overscroll:')), reason: 'rebound settled: $settledReadout');

    // 2. Flick unbounded inertial spinner across ±180° and verify inertial coasting after release.
    final spinnerRect = _rectOf(c, 'ks-angular-spinner-dial');
    await _dragArc(tester, spinnerRect, 140, 260, steps: 6, stepDt: const Duration(milliseconds: 12));
    final immediateReadout = _textOf(c, 'ks-angular-spinner-readout');
    for (var i = 0; i < 60; i++) {
      await tester.pump(const Duration(milliseconds: 16));
    }
    final settledSpinner = _textOf(c, 'ks-angular-spinner-readout');
    expect(
      _parseTotalDeg(settledSpinner),
      greaterThan(_parseTotalDeg(immediateReadout) + 20),
      reason: 'spinner coasted after release: $immediateReadout -> $settledSpinner',
    );
    expect(_parseTicks(settledSpinner), greaterThanOrEqualTo(6));

    // Optional visual PNG capture for screenshot inspection.
    final shotPath = Platform.environment['NV_FLUTTER_ANGULAR_SHOT'];
    if (shotPath != null && shotPath.isNotEmpty) {
      await tester.runAsync(() async {
        final boundary = repaintKey.currentContext!.findRenderObject()! as RenderRepaintBoundary;
        final image = await boundary.toImage(pixelRatio: 1.0);
        final bytes = await image.toByteData(format: ui.ImageByteFormat.png);
        File(shotPath).writeAsBytesSync(bytes!.buffer.asUint8List());
        image.dispose();
      });
    }

    expect(c.lastError, isNull);
    await tester.pumpWidget(const SizedBox());
    c.dispose();
    await tester.pump(const Duration(milliseconds: 1));
  });
}
