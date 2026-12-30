// Live `libnv_runtime` + Kitchen Sink corner-shape card through Flutter's `NvCanvasController`:
// round tiles use a scalar radius. The cascade composes other corner kinds into shape resources.
// Both a settled composed shape and an in-flight transition can have a runtime-owned id, so
// compare actual geometry payloads and validate the path Flutter draws.
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/live_runtime.dart';

typedef _Tile = ({int resource, int kind, int curve, double radius, Key64? shape});

_Tile _tile(NvCanvasController c, String testId) => c.withTree((t) {
      final slot = liveSlot(t, testId);
      final table = t.visual!;
      final row = t.s.rowOf(table, slot);
      expect(row, greaterThanOrEqualTo(0));
      final resource = table.resource(row, VisualTable.borderShape);
      Key64? shape;
      if (resource != 0) {
        final bytes = c.resources.payload(resource, expectedKind: VisualTable.borderShapeResourceKind)!;
        final rect = t.visualRect(slot);
        final path = nvBoxShapePath(t.boxShapes, bytes, rect);
        expect(path?.contains(rect.center), isTrue, reason: 'the published tile resolves to a filled path');
        shape = xxh64(bytes);
      }
      return (
        resource: resource,
        kind: table.enumValue(row, VisualTable.cornerShape),
        curve: table.enumValue(row, VisualTable.cornerCurve),
        radius: table.f32(row, VisualTable.borderRadius),
        shape: shape,
      );
    });

void main() {
  testKitchenSink('Kitchen Sink corner tiles animate their corner shape on libnv_runtime', (tester, c) async {
    final key = await mountGallery(tester, c, const Size(1280, 960), section: 'motion');
    await revealInGallery(tester, c, 'ks-corner-tile');
    _Tile tile() => _tile(c, 'ks-corner-tile');
    final round = tile();
    expect(round.radius, 40);
    expect(round.kind, NvCornerShapeKind.round);
    expect(round.resource, 0, reason: 'the initial radius needs no override');

    final settledShapes = <Key64>{};
    for (final (kind, expected) in [
      ('bevel', NvCornerShapeKind.bevel),
      ('scoop', NvCornerShapeKind.scoop),
      ('squircle', NvCornerShapeKind.squircle),
      ('notch', NvCornerShapeKind.notch),
      ('round', NvCornerShapeKind.round),
    ]) {
      final start = tile();
      await pressLive(tester, c, 'ks-corner-kind-$kind', frames: 21);
      final mid = tile();
      expect(mid.resource >> 24, 255, reason: 'mid-transition to $kind publishes the runtime-owned shape');
      expect(mid.shape, isNot(start.shape));
      await captureLive(tester, key, 'flutter-mid-$kind');
      await settle(tester, c, frames: 40);
      final end = tile();
      expect(end.kind, expected);
      expect(end.radius, 40);
      expect(end.shape, isNot(mid.shape), reason: 'the transition reached its destination');
      if (expected == NvCornerShapeKind.round) {
        expect(end, round, reason: 'returning to round removes the override');
      } else {
        expect(end.resource, isNot(0));
        expect(settledShapes.add(end.shape!), isTrue, reason: 'each named shape has distinct geometry');
      }
      await settle(tester, c);
      expect(tile(), end, reason: 'settled $kind shape is stable across frames');
      await captureLive(tester, key, 'flutter-end-$kind');
    }

    _Tile curve() => _tile(c, 'ks-corner-curve-tile');
    expect(curve().resource, 0);
    expect(curve().curve, NvCornerCurve.circular);
    await pressLive(tester, c, 'ks-corner-curve', frames: 21);
    expect(curve().resource >> 24, 255);
    await settle(tester, c, frames: 40);
    expect(curve().resource, 0);
    expect(curve().curve, NvCornerCurve.continuous);
    expect(c.lastError, isNull);
  });
}
