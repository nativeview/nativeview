// Live `libnv_runtime` + Kitchen Sink corner-shape card through Flutter's `NvCanvasController`:
// pressing a corner style publishes the in-flight shape as an `nv.res.box_shape` resource behind
// the tile's `Visual::border_shape`, which the scene painter draws, and the authored shape once
// the transition settles. `NV_SHOTS_DIR` saves PNGs of the
// card mid-transition and settled.
import 'dart:io';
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

/// The tile's published `Visual::border_shape`, `null` without one.
List<int>? _borderShape(NvCanvasController c, String testId) => c.withTree((t) {
      final slot = _slotByTestId(t, testId);
      expect(slot, isNot(0), reason: '$testId must be mounted');
      final table = t.s.findTable(VisualTable.key);
      final row = t.s.rowOf(table, slot);
      final id = row >= 0 ? table!.resource(row, VisualTable.borderShape) : 0;
      if (id == 0) return null;
      return c.resources.payload(id, expectedKind: VisualTable.borderShapeResourceKind)?.toList();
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

Future<void> _shot(WidgetTester tester, GlobalKey key, String name) async {
  final dir = Platform.environment['NV_SHOTS_DIR'];
  if (dir == null || dir.isEmpty) return;
  await tester.runAsync(() async {
    final boundary = key.currentContext!.findRenderObject()! as RenderRepaintBoundary;
    final image = await boundary.toImage();
    final png = await image.toByteData(format: ui.ImageByteFormat.png);
    File('$dir/$name.png').writeAsBytesSync(png!.buffer.asUint8List());
  });
}

void main() {
  late NvCanvasController c;

  setUp(() => c = openKitchenSink());

  tearDown(() {
    if (!c.isDisposed) c.dispose();
  });

  testWidgets('Kitchen Sink corner tiles animate their corner shape on libnv_runtime', (tester) async {
    final key = GlobalKey();
    tester.view.physicalSize = const Size(1280, 6000);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Align(
          alignment: Alignment.topLeft,
          child: RepaintBoundary(
            key: key,
            child: SizedBox.fromSize(size: const Size(1280, 6000), child: NvCanvasView(controller: c)),
          ),
        ),
      ),
    );
    await settle(tester, c);
    expect(c.setProps({'section': 'motion'}), isTrue);
    await _frames(tester, 30);
    final authored = _borderShape(c, 'ks-corner-tile');
    expect(authored, isNull, reason: 'round corners are the scalar radius, no shape');

    for (final kind in ['bevel', 'scoop', 'squircle', 'notch', 'round']) {
      await _press(tester, c, 'ks-corner-kind-$kind');
      await _frames(tester, 20);
      final mid = _borderShape(c, 'ks-corner-tile');
      expect(mid, isNotNull, reason: 'mid-transition to $kind there is a shape');
      await _frames(tester, 2);
      expect(_borderShape(c, 'ks-corner-tile'), isNot(mid), reason: 'and it still changes');
      await _shot(tester, key, 'flutter-mid-$kind');
      await _frames(tester, 40);
      final end = _borderShape(c, 'ks-corner-tile');
      expect(end == null, kind == 'round', reason: 'only round corners need no shape');
      await _frames(tester, 2);
      expect(_borderShape(c, 'ks-corner-tile'), end, reason: 'settled on $kind');
      await _shot(tester, key, 'flutter-end-$kind');
    }

    // Circular -> continuous curve on scalar corners: a shape only while animating.
    expect(_borderShape(c, 'ks-corner-curve-tile'), isNull);
    await _press(tester, c, 'ks-corner-curve');
    await _frames(tester, 20);
    expect(_borderShape(c, 'ks-corner-curve-tile'), isNotNull);
    await _frames(tester, 40);
    expect(_borderShape(c, 'ks-corner-curve-tile'), isNull);
    expect(c.lastError, isNull);
    await unmount(tester, c);
  });
}
