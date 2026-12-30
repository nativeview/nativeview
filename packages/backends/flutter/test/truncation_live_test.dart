// Live `libnv_runtime` + Kitchen Sink "Text truncation" card through Flutter's
// `NvCanvasController`: the core `text-overflow` cut, measured by the Dart text measurer, reaches
// the scene painter as the painted paragraph text (ellipsis, clip and custom tokens), and
// widening the card re-cuts every sample. `NV_SHOTS_DIR` saves PNGs of the card.
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/live_runtime.dart';

/// Painted paragraph text of the text node tagged [testId].
String _painted(NvCanvasController c, String testId) => c.withTree((t) {
      final slot = liveSlot(t, testId);
      final p = t.s.paragraphSlot(slot);
      return p < 0 ? '' : t.s.paragraphText(p);
    });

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
  testKitchenSink('Kitchen Sink text-overflow cuts are computed in core on libnv_runtime', (tester, c) async {
    final key = await mountGallery(tester, c, const Size(1280, 1600), section: 'overview');
    await revealInGallery(tester, c, 'ks-truncation-card');
    _expectCut(c, 'ks-trunc-ellipsis', _line, '…');
    _expectCut(c, 'ks-trunc-token', _line, '… more');
    _expectCut(c, 'ks-clamp-ellipsis', _paragraph, '…');
    expect(_painted(c, 'ks-trunc-clip'), isNot(contains('…')));
    expect(_line.startsWith(_painted(c, 'ks-trunc-clip')), isTrue);
    final narrow = _painted(c, 'ks-trunc-token');
    await captureLive(tester, key, 'flutter-truncation-narrow');

    await pressLive(tester, c, 'ks-trunc-width');
    final wide = _painted(c, 'ks-trunc-token');
    expect(wide.length, greaterThan(narrow.length), reason: 'widening re-cuts: "$narrow" -> "$wide"');
    _expectCut(c, 'ks-trunc-token', _line, '… more');
    await captureLive(tester, key, 'flutter-truncation-wide');
    expect(c.lastError, isNull);
  });
}
