import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nve_flutter/nve_flutter.dart';
import 'package:nve_flutter_test_support/nve_flutter_test_support.dart';
import 'package:nve_toggle_flutter/nve_toggle_flutter.dart';

final _toggleShape = TableShape(ToggleTable.key, ToggleTable.words, !ToggleTable.dense, ToggleTable.defaults);

NveSceneTree _toggleScene({
  bool checked = false,
  bool disabled = false,
  int? tint,
  double borderRadius = 0.0,
  Rect toggleRect = const Rect.fromLTWH(0, 0, 100, 50),
  bool withVisualChild = false,
  bool withInlineChild = false,
  bool withDisplayNoneChild = false,
  bool withHiddenInputChild = false,
}) {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 100, 50));
  final node = b.node(toggleRect, parent: root);
  b
    ..pinSlot(_toggleShape, 24)
    ..bits(_toggleShape, node, ToggleTable.checked, checked ? 1 : 0)
    ..bits(_toggleShape, node, ToggleTable.disabled, disabled ? 1 : 0)
    ..primarySlot(node, 24);
  if (tint != null) {
    b.optBits(_toggleShape, node, ToggleTable.tint, tint);
  }
  if (borderRadius > 0.0) {
    b.f32(visualShape, node, VisualTable.borderRadius, borderRadius);
  }
  if (withVisualChild) {
    b.node(const Rect.fromLTWH(0, 0, 20, 20), parent: node);
  }
  if (withInlineChild) {
    b.node(const Rect.fromLTWH(0, 0, 20, 20), parent: node, inline: true);
  }
  if (withDisplayNoneChild) {
    final hiddenBox = b.node(const Rect.fromLTWH(0, 0, 20, 20), parent: node);
    b.boxKind(hiddenBox, nveBoxKindNone);
  }
  if (withHiddenInputChild) {
    final hidden = b.node(Rect.zero, parent: node);
    b.bits(textInputShape, hidden, TextInputTable.inputKind, NveInputKind.hidden);
  }
  return b.tree();
}

void main() {
  test('checked vs unchecked, default tint, and disabled paint exact track color and thumb side', () async {
    final painter = NveScenePainter(tablePainters: <NveTablePainter>[NveToggleTablePainter()]);

    final offPx = await rasterize(100, 50, (c) {
      final saves = c.getSaveCount();
      painter.paint(c, _toggleScene(checked: false), Offset.zero);
      expect(c.getSaveCount(), saves);
    });
    // Left thumb center (~x=28, y=25) is opaque white; right track (~x=72, y=25) is translucent gray.
    expect(pixelAt(offPx, 100, 28, 25), (255, 255, 255, 255), reason: 'unchecked thumb on left');
    expect(pixelAt(offPx, 100, 72, 25).$4, lessThan(130), reason: 'unchecked track translucent');

    final defaultTintPx = await rasterize(100, 50, (c) {
      painter.paint(c, _toggleScene(checked: true), Offset.zero);
    });
    expect(pixelAt(defaultTintPx, 100, 28, 25), (0, 122, 255, 255), reason: 'default checked tint is rgb(0,122,255)');
    expect(pixelAt(defaultTintPx, 100, 72, 25), (255, 255, 255, 255), reason: 'checked thumb on right');

    final onPx = await rasterize(100, 50, (c) {
      painter.paint(c, _toggleScene(checked: true, tint: packRgba(34, 197, 94)), Offset.zero);
    });
    expect(pixelAt(onPx, 100, 28, 25), (34, 197, 94, 255), reason: 'checked custom tint track on left');
    expect(pixelAt(onPx, 100, 72, 25), (255, 255, 255, 255), reason: 'checked thumb on right');

    final disabledPx = await rasterize(100, 50, (c) {
      painter.paint(c, _toggleScene(checked: true, disabled: true, tint: packRgba(34, 197, 94)), Offset.zero);
    });
    expect(pixelAt(disabledPx, 100, 28, 25).$4, lessThan(160), reason: 'disabled dims track alpha');
    expect(pixelAt(disabledPx, 100, 72, 25).$4, lessThan(220), reason: 'disabled dims thumb alpha');
    painter.dispose();
  });

  test('defers on visual or inline children, ignores display:none and hidden input children', () async {
    final painter = NveScenePainter(tablePainters: <NveTablePainter>[NveToggleTablePainter()]);

    final deferredPx = await rasterize(100, 50, (c) {
      painter.paint(c, _toggleScene(checked: true, withVisualChild: true), Offset.zero);
    });
    expect(pixelAt(deferredPx, 100, 50, 25).$4, 0, reason: 'defers to visual fallback child');

    final inlineDeferredPx = await rasterize(100, 50, (c) {
      painter.paint(c, _toggleScene(checked: true, withInlineChild: true), Offset.zero);
    });
    expect(pixelAt(inlineDeferredPx, 100, 50, 25).$4, 0, reason: 'defers to inline fallback child');

    final displayNoneOnlyPx = await rasterize(100, 50, (c) {
      painter.paint(c, _toggleScene(checked: true, withDisplayNoneChild: true), Offset.zero);
    });
    expect(pixelAt(displayNoneOnlyPx, 100, 72, 25), (255, 255, 255, 255), reason: 'ignores display:none child');

    final hiddenOnlyPx = await rasterize(100, 50, (c) {
      painter.paint(c, _toggleScene(checked: true, withHiddenInputChild: true), Offset.zero);
    });
    expect(pixelAt(hiddenOnlyPx, 100, 72, 25), (255, 255, 255, 255), reason: 'ignores hidden input child');

    final clippedPx = await rasterize(100, 50, (c) {
      painter.paint(
        c,
        _toggleScene(checked: true, borderRadius: 24.0, toggleRect: const Rect.fromLTWH(0, 0, 50, 50)),
        Offset.zero,
      );
    });
    expect(pixelAt(clippedPx, 100, 2, 2).$4, 0, reason: 'corner clipped by borderRadius');

    final emptyPx = await rasterize(100, 50, (c) {
      final saves = c.getSaveCount();
      painter.paint(c, _toggleScene(checked: true, toggleRect: Rect.zero), Offset.zero);
      expect(c.getSaveCount(), saves);
    });
    expect(pixelAt(emptyPx, 100, 50, 25).$4, 0);

    // Unregistered painter renders nothing.
    final bare = NveScenePainter();
    final barePx = await rasterize(100, 50, (c) => bare.paint(c, _toggleScene(checked: true), Offset.zero));
    expect(pixelAt(barePx, 100, 50, 25).$4, 0);
    bare.dispose();
    painter.dispose();
  });
}
