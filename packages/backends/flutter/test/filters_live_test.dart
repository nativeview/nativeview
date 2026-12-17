// Live `libnv_runtime` + Kitchen Sink Filters card through Flutter's `NvCanvasController`:
// toggling a chip publishes the in-flight filter list as a runtime-owned `nv.res.filter_list`
// resource (generation 255) behind the tile's `Visual::filter`, which the scene painter draws as
// an `ImageFilterLayer`, and the authored list once the transition settles; the glass panel's
// `Visual::backdrop_filter` becomes a `BackdropFilterLayer`. `NV_SHOTS_DIR` saves PNGs of the card
// before, mid-transition and settled.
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

/// The node's published resource id in the `Visual` column [col].
int _visualRes(NvCanvasController c, String testId, FieldSpec col) => c.withTree((t) {
      final slot = _slotByTestId(t, testId);
      expect(slot, isNot(0), reason: '$testId must be mounted');
      final table = t.s.findTable(VisualTable.key);
      final row = t.s.rowOf(table, slot);
      return row >= 0 ? table!.resource(row, col) : 0;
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

/// Every layer of [type] under [root].
List<T> _layers<T extends Layer>(Layer? root) {
  final out = <T>[];
  void walk(Layer? l) {
    for (var cur = l; cur != null; cur = cur.nextSibling) {
      if (cur is T) out.add(cur);
      if (cur is ContainerLayer) walk(cur.firstChild);
    }
  }

  walk(root);
  return out;
}

void main() {
  late NvCanvasController c;

  setUp(() => c = openKitchenSink());

  tearDown(() {
    if (!c.isDisposed) c.dispose();
  });

  testWidgets('Kitchen Sink filter tiles animate their filter lists on libnv_runtime', (tester) async {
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
    expect(c.setProps({'section': 'motion'}), isTrue);
    await _frames(tester, 30);
    final authored = _visualRes(c, 'ks-filter-tile', VisualTable.filter);
    expect(authored, isNot(0), reason: 'the tile keeps every function at its identity');
    expect(authored >> 24, isNot(255));
    await _shot(tester, key, 'flutter-filters-none');

    for (final chip in ['blur', 'hue', 'invert', 'motion']) {
      await _press(tester, c, 'ks-filter-$chip');
    }
    await _frames(tester, 12);
    final mid = _visualRes(c, 'ks-filter-tile', VisualTable.filter);
    expect(mid >> 24, 255, reason: 'mid-transition publishes the runtime-owned list');
    expect(_visualRes(c, 'ks-backdrop-glass', VisualTable.backdropFilter) >> 24, 255,
        reason: 'the glass panel animates its backdrop list too');
    await _shot(tester, key, 'flutter-filters-mid');

    await _frames(tester, 50);
    final end = _visualRes(c, 'ks-filter-tile', VisualTable.filter);
    expect(end >> 24, isNot(255), reason: 'settled on the authored list');
    expect(end, isNot(authored));
    final root = key.currentContext!.findRenderObject()!.debugLayer;
    expect(_layers<ImageFilterLayer>(root), isNotEmpty, reason: 'content filters are image filter layers');
    expect(_layers<BackdropFilterLayer>(root), isNotEmpty, reason: 'the glass panel blurs its backdrop');
    await _shot(tester, key, 'flutter-filters-end');
    expect(c.lastError, isNull);
    await tester.pumpWidget(const SizedBox());
    c.dispose();
  });
}
