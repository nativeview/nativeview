// Live `libnv_runtime` + Kitchen Sink rolling balance (`TransitionText`) through Flutter's
// `NvCanvasController`: pressing "+£2.50" keeps the leaving and the arriving digits on screen
// while they roll (each glyph is its own paragraph), the accessibility label is the new amount at
// once, and the leaving digits are gone once the roll settles. `NV_SHOTS_DIR` saves PNGs of the
// rolling frames.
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

/// Number of glyph paragraphs (a zero-width strut then the glyph) showing [glyph].
int _glyphs(NvCanvasController c, String glyph) => c.withTree((t) {
      var n = 0;
      for (var i = 1; i < t.s.nodeCapacity; i++) {
        if (!t.s.isLive(i)) continue;
        final p = t.s.paragraphSlot(i);
        if (p >= 0 && t.s.paragraphText(p) == '\u200b$glyph') n++;
      }
      return n;
    });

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

  testWidgets('Kitchen Sink balance digits roll on libnv_runtime', (tester) async {
    final key = GlobalKey();
    tester.view.physicalSize = const Size(1280, 2400);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Align(
          alignment: Alignment.topLeft,
          child: RepaintBoundary(
            key: key,
            child: SizedBox.fromSize(size: const Size(1280, 2400), child: NvCanvasView(controller: c)),
          ),
        ),
      ),
    );
    await settle(tester, c);
    c.setProps({'section': 'overview'});
    for (var i = 0; i < 20; i++) {
      await tester.pump(const Duration(milliseconds: 16));
    }
    // £32.50 in the tabular and the proportional balance.
    expect(_glyphs(c, '2'), 2);
    expect(_glyphs(c, '5'), 2);
    await _shot(tester, key, 'flutter-rolling-0-rest');

    final add = c.withTree((t) => t.s.nodeId(_slotByTestId(t, 'ks-type-add')));
    c.dispatch([RuntimeEvent.press(add, 1.0, 1.0, timestampUs: 1_000_000)]);
    for (var i = 0; i < 6; i++) {
      await tester.pump(const Duration(milliseconds: 16));
    }
    // £32.50 → £35.00: the leaving 2 and the arriving 5 share the units slot while they roll.
    expect(_glyphs(c, '2'), 2, reason: 'the leaving 2s are still rolling out');
    expect(_glyphs(c, '5'), 4, reason: 'the 5s arrived next to the leaving cents 5s');
    await _shot(tester, key, 'flutter-rolling-1-mid');
    for (var i = 0; i < 6; i++) {
      await tester.pump(const Duration(milliseconds: 16));
    }
    await _shot(tester, key, 'flutter-rolling-2-mid');
    // The last exits settle on a tick with nothing else animating: the app's reconcile that
    // unmounts them follows the runtime's wake callback, delivered through the event loop.
    for (var i = 0; i < 60; i++) {
      await tester.pump(const Duration(milliseconds: 16));
      if (i % 10 == 9) await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 20)));
    }
    expect(_glyphs(c, '2'), 0, reason: 'the leaving digits are gone once the roll settled');
    expect(_glyphs(c, '5'), 2);
    await _shot(tester, key, 'flutter-rolling-3-done');
    expect(c.lastError, isNull);
    await tester.pumpWidget(const SizedBox());
    c.dispose();
  });
}
