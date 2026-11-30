import 'package:flutter/painting.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nve_flutter/nve_flutter.dart';

import 'src/test_support.dart';

/// The top-layer policy on a fixture press at [p]: the hit is the deepest node under it (these
/// fixtures carry no `pointer-events`, `visibility` or transforms; live hosts ask the runtime).
TopLayerPress _press(NveSceneTree t, Offset p) {
  final i = t.deepestAt(p, (_) => true);
  return t.topLayerPress(p, i == null ? 0 : t.s.nodeId(i));
}

void main() {
  test('open overlay escapes clipped overflow-hidden ancestor and paints backdrop scrim', () async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
    b.bits(visualShape, root, VisualTable.background, packRgba(255, 255, 255));

    // Narrow overflow:hidden ancestor at (0, 0, 20, 20).
    final clipCard = b.node(const Rect.fromLTWH(0, 0, 20, 20), parent: root);
    b.bits(visualShape, clipCard, VisualTable.overflowX, NveOverflow.hidden);
    b.bits(visualShape, clipCard, VisualTable.overflowY, NveOverflow.hidden);

    // Closed overlay inside clipCard (must not paint anywhere).
    final closedOv = b.node(const Rect.fromLTWH(0, 0, 100, 100), parent: clipCard);
    b.attach(overlayShape, closedOv);
    b.bits(visualShape, closedOv, VisualTable.background, packRgba(255, 0, 0));

    // Open modal overlay inside clipCard, hoisted to viewport (40, 40, 30, 30) with scrim.
    final openOv = b.node(const Rect.fromLTWH(0, 0, 30, 30), parent: clipCard);
    b.attach(overlayShape, openOv);
    b.bits(visualShape, openOv, VisualTable.background, packRgba(0, 200, 0));
    // Scrim color comes from the item (RGBA8888 rgba(15, 23, 42, 0.55)); no host default exists.
    b.overlay(openOv, const Rect.fromLTWH(40, 40, 30, 30),
        flags: nveOverlayFlagModal | nveOverlayFlagBackdropScrim, backdropColor: packRgba(15, 23, 42, 140));

    final tree = b.tree();
    final painter = NveScenePainter();
    final rgba = await rasterize(100, 100, (canvas) => painter.paint(canvas, tree, Offset.zero));
    painter.dispose();

    // Outside the open overlay (e.g. (10, 10)): white blended under rgba(15, 23, 42, 0.55) scrim.
    final scrimPx = pixelAt(rgba, 100, 10, 10);
    expect(scrimPx.$1, inInclusiveRange(115, 130));
    expect(scrimPx.$2, inInclusiveRange(120, 136));
    expect(scrimPx.$3, inInclusiveRange(130, 148));

    // Inside the open overlay (50, 50) — well outside clipCard (0..20): solid green (0, 200, 0).
    final ovPx = pixelAt(rgba, 100, 50, 50);
    expect(ovPx, (0, 200, 0, 255));
    // The closed overlay is HIDDEN: alive in the scene, omitted from hit-testing.
    expect(tree.s.overlays.topLayerState(closedOv), nveTopLayerStateHidden);
    expect(tree.deepestAt(const Offset(10, 10), (i) => i == closedOv), isNull);
  });

  test('scrim paints the published backdrop color of each item', () async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
    b.bits(visualShape, root, VisualTable.background, packRgba(255, 255, 255));
    final ov = b.node(const Rect.fromLTWH(0, 0, 10, 10), parent: root);
    b.attach(overlayShape, ov);
    b.overlay(ov, const Rect.fromLTWH(90, 90, 10, 10),
        flags: nveOverlayFlagModal | nveOverlayFlagBackdropScrim, backdropColor: packRgba(255, 0, 0, 255));
    final painter = NveScenePainter();
    final rgba = await rasterize(100, 100, (canvas) => painter.paint(canvas, b.tree(), Offset.zero));
    painter.dispose();
    expect(pixelAt(rgba, 100, 10, 10), (255, 0, 0, 255));
  });

  test('light dismiss never fires on the anchor; elsewhere it closes the popover', () {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 200, 200));
    final anchor = b.node(const Rect.fromLTWH(10, 10, 40, 20), parent: root);
    final pop = b.node(const Rect.fromLTWH(0, 0, 60, 40), parent: root);
    b.attach(overlayShape, pop);
    b.overlay(pop, const Rect.fromLTWH(10, 40, 60, 40), flags: nveOverlayFlagLightDismiss, layer: 0, anchor: anchor);
    final t = b.tree();
    expect(_press(t, const Offset(20, 20)).outcome, OverlayPress.inside, reason: 'the anchor toggles the popover itself');
    expect(_press(t, const Offset(30, 50)).outcome, OverlayPress.inside);
    expect(_press(t, const Offset(150, 150)), (outcome: OverlayPress.lightDismiss, target: pop, modalBarrier: false));
  });

  test('top-layer hit-testing, scroll isolation, light-dismiss, alert modal, manual toast, and semantics', () {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 200, 200));
    final scroller = b.node(const Rect.fromLTWH(0, 0, 200, 200), parent: root);
    b.attach(scrollShape, scroller);
    final bgBtn = b.node(const Rect.fromLTWH(10, 10, 40, 20), parent: scroller);
    b.events(interactionShape, bgBtn, InteractionTable.eventsWord, NveInteractionEventSet.press);
    b.str(textShape, bgBtn, TextTable.text, 'Background');

    // Open modal overlay with light-dismiss at (60, 60, 80, 60) with a child button.
    final modal = b.node(const Rect.fromLTWH(0, 0, 80, 60), parent: scroller);
    b.attach(overlayShape, modal);
    final modalBtn = b.node(const Rect.fromLTWH(10, 10, 60, 20), parent: modal);
    b.events(interactionShape, modalBtn, InteractionTable.eventsWord, NveInteractionEventSet.press);
    b.str(textShape, modalBtn, TextTable.text, 'Confirm');
    b.overlay(
      modal,
      const Rect.fromLTWH(60, 60, 80, 60),
      flags: nveOverlayFlagModal | nveOverlayFlagBackdropScrim | nveOverlayFlagLightDismiss | nveOverlayFlagCloseOnEscape,
    );

    // MANUAL toast above modal at (150, 150, 40, 30): flags == 0.
    final toast = b.node(const Rect.fromLTWH(0, 0, 40, 30), parent: root);
    b.attach(overlayShape, toast);
    b.str(textShape, toast, TextTable.text, 'Saved');
    b.overlay(toast, const Rect.fromLTWH(150, 150, 40, 30), flags: 0, layer: 0);
    // The runtime's facts: the modal is the inert root and owns the close request (the toast on
    // top is MANUAL).
    b
      ..topmostModal = modal
      ..closeTarget = modal;

    final tree = b.tree();

    // visualRect of modalBtn resolves in viewport coordinates (60+10, 60+10).
    expect(tree.visualRect(modalBtn), const Rect.fromLTWH(70, 70, 60, 20));

    // Backdrop blocks background scroll container; inside modal has no scroll container.
    expect(tree.deepestAt(const Offset(15, 15), tree.isScrollContainer), isNull);
    expect(tree.isBlockedByModalBackdrop(const Offset(15, 15)), isTrue);
    expect(tree.isBlockedByModalBackdrop(const Offset(80, 80)), isFalse);

    // Pressing on backdrop passes through MANUAL toast and light-dismisses the modal below it.
    expect(_press(tree, const Offset(15, 15)), (outcome: OverlayPress.lightDismiss, target: modal, modalBarrier: true));

    // Pressing inside the modal reaches it; a manual toast takes no part in light dismiss (HTML
    // `closedby="any"`): a press on it still closes the modal, and the toast is no barrier.
    expect(_press(tree, const Offset(80, 75)).outcome, OverlayPress.inside);
    expect(_press(tree, const Offset(160, 160)), (outcome: OverlayPress.lightDismiss, target: modal, modalBarrier: false));

    // Semantics omits background button behind modal, exposes modal + toast above it.
    final sem = NveCanvasSemanticsAssembler().build(tree, const Rect.fromLTWH(0, 0, 200, 200), (_, __) {});
    final labels = [for (final n in sem) n.label];
    expect(labels, isNot(contains('Background')));
    expect(labels, containsAll(<String>['Confirm', 'Saved']));
  });

  test('alert modal blocks backdrop without light-dismiss and manual-only toast passes through', () {
    // Alert modal (isModal, !lightDismiss).
    final b1 = SceneBuilder();
    final root1 = b1.node(const Rect.fromLTWH(0, 0, 200, 200));
    final alert = b1.node(const Rect.fromLTWH(0, 0, 80, 40), parent: root1);
    b1.attach(overlayShape, alert);
    b1.overlay(alert, const Rect.fromLTWH(60, 60, 80, 40), flags: nveOverlayFlagModal | nveOverlayFlagBackdropScrim);
    b1.topmostModal = alert; // the fact the runtime publishes; the press never reads the MODAL flag
    final t1 = b1.tree();
    expect(_press(t1, const Offset(10, 10)), (outcome: OverlayPress.blockedByModal, target: 0, modalBarrier: true));

    // MANUAL toast alone: non-blocking, not Escape-dismissible, background scroll still reachable.
    final b2 = SceneBuilder();
    final root2 = b2.node(const Rect.fromLTWH(0, 0, 200, 200));
    final scroller2 = b2.node(const Rect.fromLTWH(0, 0, 200, 200), parent: root2);
    b2.attach(scrollShape, scroller2);
    final toast = b2.node(const Rect.fromLTWH(0, 0, 40, 20), parent: scroller2);
    b2.attach(overlayShape, toast);
    b2.overlay(toast, const Rect.fromLTWH(150, 170, 40, 20), flags: 0, layer: 0);
    final t2 = b2.tree();
    expect(_press(t2, const Offset(10, 10)), (outcome: OverlayPress.none, target: 0, modalBarrier: false));
    expect(t2.isBlockedByModalBackdrop(const Offset(10, 10)), isFalse);
    expect(t2.deepestAt(const Offset(10, 10), t2.isScrollContainer), scroller2);
  });

  test('semantics hide everything beneath the topmost_modal fact, not beneath modal flags', () {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 200, 200));
    final bg = b.node(const Rect.fromLTWH(0, 0, 50, 20), parent: root);
    b.str(textShape, bg, TextTable.text, 'Background');
    final dlg = b.node(const Rect.fromLTWH(0, 0, 80, 40), parent: root);
    b.attach(overlayShape, dlg);
    b.str(textShape, dlg, TextTable.text, 'Dialog');
    b.overlay(dlg, const Rect.fromLTWH(60, 60, 80, 40), flags: nveOverlayFlagModal);
    List<String?> labels() =>
        [for (final n in NveCanvasSemanticsAssembler().build(b.tree(), const Rect.fromLTWH(0, 0, 200, 200), (_, __) {})) n.label];
    expect(labels(), containsAll(<String>['Background', 'Dialog']), reason: 'no topmost_modal fact: nothing inert');
    b.topmostModal = dlg;
    expect(labels(), isNot(contains('Background')));
    expect(labels(), contains('Dialog'));
  });
}
