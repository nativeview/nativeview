// Live `libnv_runtime` + Kitchen Sink Lists card through Flutter's `NvCanvasController`: the
// engine-generated marker of every list item reaches the Flutter scene painter as a compiled
// paragraph (`1. `, `IV. `, `Part a — `), and adding an item or reversing the list renumbers
// every marker. `NV_SHOTS_DIR` saves PNGs of the card.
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

/// Marker text of every item of the list tagged [testId] (each item's first child).
List<String> _markers(NvCanvasController c, String testId) => c.withTree((t) {
      final list = _slotByTestId(t, testId);
      expect(list, isNot(0), reason: '$testId must be mounted');
      return [
        for (final item in t.s.children(list))
          () {
            final marker = t.s.children(t.s.indexOf(item)).first;
            final p = t.s.paragraphSlot(t.s.indexOf(marker));
            return p < 0 ? '' : t.s.paragraphText(p);
          }(),
      ];
    });

Future<void> _press(WidgetTester tester, NvCanvasController c, String testId) async {
  final id = c.withTree((t) => t.s.nodeId(_slotByTestId(t, testId)));
  c.dispatch([RuntimeEvent.press(id, 1.0, 1.0, timestampUs: 1_000_000)]);
  for (var i = 0; i < 6; i++) {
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

  testWidgets('Kitchen Sink list markers are numbered by the engine on libnv_runtime', (tester) async {
    final key = GlobalKey();
    tester.view.physicalSize = const Size(1280, 1600);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Align(
          alignment: Alignment.topLeft,
          child: RepaintBoundary(
            key: key,
            child: SizedBox.fromSize(size: const Size(1280, 1600), child: NvCanvasView(controller: c)),
          ),
        ),
      ),
    );
    await settle(tester, c);
    c.setProps({'section': 'overview'}); // also the first section: then nothing changes
    for (var i = 0; i < 20; i++) {
      await tester.pump(const Duration(milliseconds: 16));
    }
    expect(_markers(c, 'ks-lists-ordered'), ['1. ', '2. ', '3. ']);
    expect(_markers(c, 'ks-lists-roman'), ['IV. ', 'V. ', 'VI. ']);
    expect(_markers(c, 'ks-lists-template'), ['Part a — ', 'Part b — ', 'Part c — ']);
    expect(_markers(c, 'ks-lists-bullets'), ['▪\u{FE0E} ', '▪\u{FE0E} ', '▪\u{FE0E} ']);
    await _shot(tester, key, 'flutter-lists');

    await _press(tester, c, 'ks-lists-add');
    await _press(tester, c, 'ks-lists-reverse');
    expect(_markers(c, 'ks-lists-ordered'), ['4. ', '3. ', '2. ', '1. ']);
    await _press(tester, c, 'ks-lists-position');
    await _shot(tester, key, 'flutter-lists-reversed-inside');
    expect(c.lastError, isNull);
    await tester.pumpWidget(const SizedBox());
    c.dispose();
  });
}
