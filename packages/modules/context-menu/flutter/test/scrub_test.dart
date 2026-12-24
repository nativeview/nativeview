import 'dart:typed_data';

import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_context_menu_flutter/nativeview_context_menu_flutter.dart';
import 'package:nativeview_context_menu_flutter/src/accessory_surface.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

final class _NoResources implements NvSceneResources {
  @override
  final ResourceVersions versions = ResourceVersions();

  @override
  Uint8List? payload(int resourceId, {required Key64 expectedKind}) => null;
}

/// Answers scrub samples as core would with the threshold already crossed (core's own tests cover
/// the state machine), and records them.
final class _Core extends NvSceneCanvasController {
  _Core(SceneReader scene) : super(scene: scene, resources: _NoResources());

  final List<RuntimeEvent> scrubs = <RuntimeEvent>[];
  bool accepts = true;
  (int, int) _over = (0, 0);

  @override
  int dispatchPointer(RuntimeEvent sample) {
    super.dispatchPointer(sample);
    if (!sample.isScrub) return 0;
    scrubs.add(sample);
    final target = (sample.nodeId, sample.payload4);
    if (!accepts || target == (0, 0)) {
      _over = (0, 0);
      return 0;
    }
    final entered = target != _over;
    _over = target;
    return nvPointerOutcomeTargeted |
        switch (sample.interaction) {
          NvInteractionEvent.pointerUp => nvPointerOutcomeHapticImpact,
          _ => entered ? nvPointerOutcomeHapticSelection : 0,
        };
  }

  List<NvInteractionEvent?> get kinds => <NvInteractionEvent?>[for (final s in scrubs) s.interaction];
}

final class _Fixture {
  _Fixture._(this.core, this.reactionId, this.snapshot, this.events);

  factory _Fixture() {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 800, 600));
    final trigger = b.node(const Rect.fromLTWH(120, 240, 160, 60), parent: root);
    final bar = b.node(const Rect.fromLTWH(-10000, 0, 140, 36), parent: root);
    final reaction = b.node(const Rect.fromLTWH(-10000, 0, 40, 36), parent: bar);
    b.events(interactionShape, reaction, InteractionTable.eventsWord, NvInteractionEventSet.press);
    final tree = b.tree();
    final core = _Core(tree.s);
    final events = <RuntimeEvent>[];
    core.onEvent = events.add;
    return _Fixture._(
      core,
      tree.s.nodeId(reaction),
      NvContextMenuOverlaySnapshot(
        nodeId: tree.s.nodeId(trigger),
        rect: const Rect.fromLTWH(120, 240, 160, 60),
        textStyle: const NvTextStyle(),
        visible: true,
        disabled: false,
        zOrder: 1,
        spec: NvContextMenuSpec(
          accessories: <NvContextMenuAccessory>[
            NvContextMenuAccessory(
              nodeId: tree.s.nodeId(bar),
              location: NvAccessoryLocation.preview,
              edge: NvAccessoryEdge.top,
              alignment: NvAccessoryAlignment.center,
              offsetY: -12,
              interactive: true,
              transition: NvAccessoryTransition.slide,
            ),
          ],
          items: const <NvContextMenuItem>[
            NvContextMenuItem.action(id: 1, title: 'Reply'),
            NvContextMenuItem.action(id: 2, title: 'Delete', attributes: nvActionAttrDisabled),
          ],
        ),
        deferred: NvContextMenuDeferred.empty,
        label: '',
        pointerEventsNone: false,
      ),
      events,
    );
  }

  final _Core core;
  final int reactionId;
  final NvContextMenuOverlaySnapshot snapshot;
  final List<RuntimeEvent> events;

  Iterable<int> menuEvents(int event) =>
      events.where((e) => e.table == ContextMenuTable.key && e.event == event).map((e) => e.rawPayload![0]);

  Future<void> pump(WidgetTester tester) => tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: Builder(
              builder: (BuildContext context) => Stack(
                children: <Widget>[
                  Positioned.fromRect(
                    rect: snapshot.rect,
                    child: const NvContextMenuFlutterOverlay().buildOverlay(context, core, snapshot),
                  ),
                ],
              ),
            ),
          ),
        ),
      );

  /// Holds a finger on the trigger until its menu is open.
  Future<TestGesture> hold(WidgetTester tester) async {
    await pump(tester);
    final finger = await tester.startGesture(const Offset(180, 270));
    await tester.pump(kLongPressTimeout + const Duration(milliseconds: 50));
    await tester.pumpAndSettle();
    expect(find.text('Reply'), findsOneWidget);
    expect(core.kinds, <NvInteractionEvent>[NvInteractionEvent.pointerDown]);
    return finger;
  }

  Offset reaction(WidgetTester tester) =>
      tester.getRect(find.byType(NvAccessorySurface)).centerLeft + const Offset(20, 0);
}

Color? _highlight(WidgetTester tester, String row) {
  final box = tester.widgetList<DecoratedBox>(
    find.ancestor(of: find.text(row), matching: find.byType(DecoratedBox)),
  ).firstWhere((b) => b.position == DecorationPosition.foreground);
  return (box.decoration as BoxDecoration).color;
}

void main() {
  testWidgets('hold, drag onto a reaction and release feeds core one uninterrupted pointer', (tester) async {
    final f = _Fixture();
    final finger = await f.hold(tester);
    await finger.moveTo(f.reaction(tester));
    expect(f.core.scrubs.last.nodeId, f.reactionId);
    await finger.up();
    expect(f.core.kinds, <NvInteractionEvent>[
      NvInteractionEvent.pointerDown,
      NvInteractionEvent.pointerMove,
      NvInteractionEvent.pointerUp,
    ]);
    expect(f.core.scrubs.map((s) => s.pointerId).toSet(), hasLength(1));
    expect(f.core.scrubs.last.nodeId, f.reactionId);
    // Core presses the node; the menu waits for the app.
    await tester.pumpAndSettle();
    expect(find.text('Reply'), findsOneWidget);
    expect(f.menuEvents(ContextMenuTable.eventAction), isEmpty);
  });

  testWidgets('a row highlights while core targets it and activates once on release', (tester) async {
    final f = _Fixture();
    final finger = await f.hold(tester);
    await finger.moveTo(tester.getCenter(find.text('Reply')));
    await tester.pump();
    expect(f.core.scrubs.last.nodeId, 0);
    expect(f.core.scrubs.last.payload4, isNonZero);
    expect(_highlight(tester, 'Reply'), isNotNull);
    await finger.moveTo(f.reaction(tester));
    await tester.pump();
    expect(_highlight(tester, 'Reply'), isNull);
    await finger.moveTo(tester.getCenter(find.text('Reply')));
    await finger.up();
    await tester.pumpAndSettle();
    expect(f.menuEvents(ContextMenuTable.eventAction), <int>[1]);
    expect(find.text('Reply'), findsNothing);
  });

  testWidgets('disabled rows, empty space and a release core refuses activate nothing', (tester) async {
    final f = _Fixture();
    final finger = await f.hold(tester);
    await finger.moveTo(tester.getCenter(find.text('Delete')));
    expect((f.core.scrubs.last.nodeId, f.core.scrubs.last.payload4), (0, 0));
    await finger.moveTo(const Offset(790, 590));
    expect((f.core.scrubs.last.nodeId, f.core.scrubs.last.payload4), (0, 0));
    f.core.accepts = false;
    await finger.moveTo(tester.getCenter(find.text('Reply')));
    await tester.pump();
    expect(_highlight(tester, 'Reply'), isNull);
    await finger.up();
    await tester.pumpAndSettle();
    expect(f.menuEvents(ContextMenuTable.eventAction), isEmpty);
    expect(find.text('Reply'), findsOneWidget, reason: 'the menu stays open');
  });

  testWidgets('a cancelled pointer and a menu dismissed mid-drag end the scrub', (tester) async {
    final f = _Fixture();
    final finger = await f.hold(tester);
    await finger.moveTo(tester.getCenter(find.text('Reply')));
    await finger.cancel();
    await tester.pump();
    expect(f.core.kinds.last, NvInteractionEvent.pointerCancel);
    expect(_highlight(tester, 'Reply'), isNull);
    expect(find.text('Reply'), findsOneWidget);

    // The system back button closes the menu, not the page below it.
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(find.text('Reply'), findsNothing);
    expect(find.byType(Scaffold), findsOneWidget);

    f.core.scrubs.clear();
    final again = await f.hold(tester);
    await again.moveTo(tester.getCenter(find.text('Reply')));
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(f.core.kinds.last, NvInteractionEvent.pointerCancel);
    final count = f.core.scrubs.length;
    await again.up();
    expect(f.core.scrubs, hasLength(count));
    expect(f.menuEvents(ContextMenuTable.eventAction), isEmpty);
  });

  testWidgets('a held primary mouse button never opens the menu; a held secondary one scrubs', (tester) async {
    final f = _Fixture();
    await f.pump(tester);
    final primary = await tester.startGesture(const Offset(180, 270), kind: PointerDeviceKind.mouse);
    await tester.pump(const Duration(seconds: 1));
    await tester.pumpAndSettle();
    expect(find.text('Reply'), findsNothing);
    await primary.up();

    final secondary = await tester.startGesture(
      const Offset(180, 270),
      kind: PointerDeviceKind.mouse,
      buttons: kSecondaryMouseButton,
    );
    await tester.pump(kPressTimeout);
    await tester.pumpAndSettle();
    await secondary.moveTo(tester.getCenter(find.text('Reply')));
    await secondary.up();
    await tester.pumpAndSettle();
    expect(f.menuEvents(ContextMenuTable.eventAction), <int>[1]);
  });
}
