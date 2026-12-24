// Live `libnv_runtime` + Kitchen Sink "Text truncation" card through Flutter's
// `NvCanvasController`: the core `text-overflow` cut, measured by the Dart text measurer, reaches
// the scene painter as the painted paragraph text (ellipsis, clip and custom tokens), and
// widening the card re-cuts every sample. `NV_SHOTS_DIR` saves PNGs of the card.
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

/// Painted paragraph text of the text node tagged [testId].
String _painted(NvCanvasController c, String testId) => c.withTree((t) {
      final slot = _slotByTestId(t, testId);
      expect(slot, isNot(0), reason: '$testId must be mounted');
      final p = t.s.paragraphSlot(slot);
      return p < 0 ? '' : t.s.paragraphText(p);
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

const _line = 'The quick brown fox jumps over the lazy dog near the riverbank';
const _paragraph = 'Text that does not fit its line clamp ends at a cut.';

void _expectCut(NvCanvasController c, String testId, String full, String mark) {
  final painted = _painted(c, testId);
  expect(painted.endsWith(mark), isTrue, reason: '$testId: $painted ends with "$mark"');
  final kept = painted.substring(0, painted.length - mark.length);
  expect(kept, isNotEmpty, reason: '$testId keeps a prefix');
  expect(full.startsWith(kept), isTrue, reason: '$testId: "$kept" is a prefix of the text');
  expect(kept.length, lessThan(full.length));
}

void main() {
  late NvCanvasController c;

  setUp(() => c = openKitchenSink());

  tearDown(() {
    if (!c.isDisposed) c.dispose();
  });

  testWidgets('Kitchen Sink text-overflow cuts are computed in core on libnv_runtime', (tester) async {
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
    _expectCut(c, 'ks-trunc-ellipsis', _line, '…');
    _expectCut(c, 'ks-trunc-token', _line, '… more');
    _expectCut(c, 'ks-clamp-ellipsis', _paragraph, '…');
    expect(_painted(c, 'ks-trunc-clip'), isNot(contains('…')));
    expect(_line.startsWith(_painted(c, 'ks-trunc-clip')), isTrue);
    final narrow = _painted(c, 'ks-trunc-token');
    await _shot(tester, key, 'flutter-truncation-narrow');

    await _press(tester, c, 'ks-trunc-width');
    final wide = _painted(c, 'ks-trunc-token');
    expect(wide.length, greaterThan(narrow.length), reason: 'widening re-cuts: "$narrow" -> "$wide"');
    _expectCut(c, 'ks-trunc-token', _line, '… more');
    await _shot(tester, key, 'flutter-truncation-wide');
    expect(c.lastError, isNull);
    await tester.pumpWidget(const SizedBox());
    c.dispose();
  });
}
