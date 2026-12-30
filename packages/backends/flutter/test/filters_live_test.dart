// Live `libnv_runtime` + Kitchen Sink Filters card through Flutter's `NvCanvasController`:
// toggling a chip publishes the in-flight filter list as a runtime-owned `nv.res.filter_list`
// resource (generation 255) behind the tile's `Visual::filter`, which the scene painter draws as
// an `ImageFilterLayer`, and the authored list once the transition settles; the glass panel's
// `Visual::backdrop_filter` becomes a `BackdropFilterLayer`. `NV_SHOTS_DIR` saves PNGs of the card
// before, mid-transition and settled.

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/live_runtime.dart';

/// The node's published resource id in the `Visual` column [col].
int _visualRes(NvCanvasController c, String testId, FieldSpec col) => c.withTree((t) {
      final slot = liveSlot(t, testId);
      final table = t.s.findTable(VisualTable.key);
      final row = t.s.rowOf(table, slot);
      return row >= 0 ? table!.resource(row, col) : 0;
    });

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
  testKitchenSink('Kitchen Sink filter tiles animate their filter lists on libnv_runtime', (tester, c) async {
    final key = await mountGallery(tester, c, const Size(1280, 2400), section: 'motion');
    final authored = _visualRes(c, 'ks-filter-tile', VisualTable.filter);
    expect(authored, isNot(0), reason: 'the tile keeps every function at its identity');
    expect(authored >> 24, isNot(255));
    await captureLive(tester, key, 'flutter-filters-none');

    for (final chip in ['blur', 'hue', 'invert', 'motion']) {
      await pressLive(tester, c, 'ks-filter-$chip', frames: 1);
    }
    await settle(tester, c, frames: 12);
    final mid = _visualRes(c, 'ks-filter-tile', VisualTable.filter);
    expect(mid >> 24, 255, reason: 'mid-transition publishes the runtime-owned list');
    expect(_visualRes(c, 'ks-backdrop-glass', VisualTable.backdropFilter) >> 24, 255,
        reason: 'the glass panel animates its backdrop list too');
    await captureLive(tester, key, 'flutter-filters-mid');

    await settle(tester, c, frames: 50);
    final end = _visualRes(c, 'ks-filter-tile', VisualTable.filter);
    expect(end >> 24, isNot(255), reason: 'settled on the authored list');
    expect(end, isNot(authored));
    final root = key.currentContext!.findRenderObject()!.debugLayer;
    expect(_layers<ImageFilterLayer>(root), isNotEmpty, reason: 'content filters are image filter layers');
    expect(_layers<BackdropFilterLayer>(root), isNotEmpty, reason: 'the glass panel blurs its backdrop');
    await captureLive(tester, key, 'flutter-filters-end');
    expect(c.lastError, isNull);
  });
}
