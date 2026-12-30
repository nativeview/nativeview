// Live `libnv_runtime` + Kitchen Sink Lists card through Flutter's `NvCanvasController`: the
// engine-generated marker of every list item reaches the Flutter scene painter as a compiled
// paragraph (`1. `, `IV. `, `Part a — `), and adding an item or reversing the list renumbers
// every marker. `NV_SHOTS_DIR` saves PNGs of the card.
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/live_runtime.dart';

/// Marker text of every item of the list tagged [testId] (each item's first child).
List<String> _markers(NvCanvasController c, String testId) => c.withTree((t) {
      final list = liveSlot(t, testId);
      return [
        for (final item in t.s.children(list))
          () {
            final marker = t.s.children(t.s.indexOf(item)).first;
            final p = t.s.paragraphSlot(t.s.indexOf(marker));
            return p < 0 ? '' : t.s.paragraphText(p);
          }(),
      ];
    });

void main() {
  testKitchenSink('Kitchen Sink list markers are numbered by the engine on libnv_runtime', (tester, c) async {
    final key = await mountGallery(tester, c, const Size(1280, 1600), section: 'overview');
    await revealInGallery(tester, c, 'ks-lists-card');
    expect(_markers(c, 'ks-lists-ordered'), ['1. ', '2. ', '3. ']);
    expect(_markers(c, 'ks-lists-roman'), ['IV. ', 'V. ', 'VI. ']);
    expect(_markers(c, 'ks-lists-template'), ['Part a — ', 'Part b — ', 'Part c — ']);
    expect(_markers(c, 'ks-lists-bullets'), ['▪\u{FE0E} ', '▪\u{FE0E} ', '▪\u{FE0E} ']);
    await captureLive(tester, key, 'flutter-lists');

    await pressLive(tester, c, 'ks-lists-add');
    await pressLive(tester, c, 'ks-lists-reverse');
    expect(_markers(c, 'ks-lists-ordered'), ['4. ', '3. ', '2. ', '1. ']);
    await pressLive(tester, c, 'ks-lists-position');
    await captureLive(tester, key, 'flutter-lists-reversed-inside');
    expect(c.lastError, isNull);
  });
}
