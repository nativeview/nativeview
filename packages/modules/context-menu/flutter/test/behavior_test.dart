import 'dart:typed_data';

import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_context_menu_flutter/nativeview_context_menu_flutter.dart';
import 'package:nativeview_context_menu_flutter/src/accessory_surface.dart';
import 'package:nativeview_context_menu_flutter/src/items.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

final _contextMenuShape = TableShape(
  ContextMenuTable.key,
  ContextMenuTable.words,
  !ContextMenuTable.dense,
  ContextMenuTable.defaults,
);

final class _MapResources implements NvSceneResources {
  _MapResources(this._entries);

  final Map<int, ({Key64 kind, Uint8List bytes})> _entries;

  @override
  final ResourceVersions versions = ResourceVersions();

  @override
  Uint8List? payload(int resourceId, {required Key64 expectedKind}) {
    final entry = _entries[resourceId];
    if (entry == null || entry.kind != expectedKind) return null;
    return entry.bytes;
  }
}

Uint8List _encodeDeferredEmptyEntry(int revision, int deferredId) {
  final words = Uint32List.fromList(<int>[nvContextMenuWireVersion, revision, 1, deferredId, 0]);
  return words.buffer.asUint8List();
}

void main() {
  test('NvContextMenuFlutterOverlay advertises ContextMenuTable.key and preserves table painting', () {
    const overlay = NvContextMenuFlutterOverlay();
    expect(overlay.tableKey, ContextMenuTable.key);
    expect(overlay.suppressesTablePainter, isFalse);
  });

  test('NvContextMenuFlutterOverlay captures label, spec, and deferred payloads from scene resources', () {
    const spec = NvContextMenuSpec(
      title: 'Card actions',
      items: <NvContextMenuItem>[
        NvContextMenuItem.action(id: 1, title: 'Copy'),
        NvContextMenuItem.deferred(deferredId: 7),
      ],
    );
    final specBytes = NvContextMenuCodec.encodeSpec(spec)!;
    final deferredBytes = _encodeDeferredEmptyEntry(3, 7);

    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 200, 120));
    final target = b.node(const Rect.fromLTWH(10, 10, 100, 40), parent: root);
    b
      ..pinSlot(_contextMenuShape, 25)
      ..str(_contextMenuShape, target, ContextMenuTable.label, 'Card menu')
      ..bits(_contextMenuShape, target, ContextMenuTable.spec, 11)
      ..bits(_contextMenuShape, target, ContextMenuTable.deferredResolution, 12)
      ..bits(_contextMenuShape, target, ContextMenuTable.dismissRevision, 4);

    final resources = _MapResources(<int, ({Key64 kind, Uint8List bytes})>{
      11: (kind: ContextMenuTable.specResourceKind, bytes: specBytes),
      12: (kind: ContextMenuTable.deferredResolutionResourceKind, bytes: deferredBytes),
    });

    const overlay = NvContextMenuFlutterOverlay();
    final captured = captureTableOverlays(
      b.tree(),
      const <NvTableOverlay<NvOverlayNodeSnapshot>>[overlay],
      resources: resources,
    );
    expect(captured.entries, hasLength(1));
    final snap = captured.entries.single.snapshot as NvContextMenuOverlaySnapshot;
    expect(snap.label, 'Card menu');
    expect(snap.spec, spec);
    expect(snap.deferred.revision, 3);
    expect(snap.deferred.entries[7], isEmpty);
    expect(snap.disabled, isFalse);
    expect(snap.dismissRevision, 4);
  });

  testWidgets('NvContextMenuFlutterOverlay mounts accessories and dismisses on dismissRevision bump',
      (WidgetTester tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 500, 400));
    final trigger = b.node(const Rect.fromLTWH(120, 140, 160, 60), parent: root);
    final accInteractive = b.node(const Rect.fromLTWH(-10000, 0, 140, 36), parent: root);
    final accPassive = b.node(const Rect.fromLTWH(-10000, 50, 90, 28), parent: root);
    final tree = b.tree();
    final accInteractiveId = tree.s.nodeId(accInteractive);
    final accPassiveId = tree.s.nodeId(accPassive);
    final triggerId = tree.s.nodeId(trigger);

    final dispatched = <RuntimeEvent>[];
    final controller = NvSceneCanvasController(
      scene: tree.s,
      resources: _MapResources(const <int, ({Key64 kind, Uint8List bytes})>{}),
    )..onEvent = dispatched.add;

    final spec = NvContextMenuSpec(
      title: 'Message',
      accessories: <NvContextMenuAccessory>[
        NvContextMenuAccessory(
          nodeId: accInteractiveId,
          location: NvAccessoryLocation.preview,
          edge: NvAccessoryEdge.top,
          alignment: NvAccessoryAlignment.center,
          offsetY: -12,
          interactive: true,
        ),
        NvContextMenuAccessory(
          nodeId: accPassiveId,
          location: NvAccessoryLocation.menu,
          edge: NvAccessoryEdge.bottom,
          alignment: NvAccessoryAlignment.end,
          offsetY: 8,
          interactive: false,
        ),
      ],
      items: const <NvContextMenuItem>[
        NvContextMenuItem.action(id: 1, title: 'Reply'),
      ],
    );

    const overlay = NvContextMenuFlutterOverlay();
    NvContextMenuOverlaySnapshot makeSnap(int dismissRev) => NvContextMenuOverlaySnapshot(
          nodeId: triggerId,
          rect: const Rect.fromLTWH(120, 140, 160, 60),
          textStyle: const NvTextStyle(),
          visible: true,
          disabled: false,
          zOrder: 1,
          spec: spec,
          deferred: NvContextMenuDeferred.empty,
          label: 'Message menu',
          pointerEventsNone: false,
          dismissRevision: dismissRev,
        );

    final revNotifier = ValueNotifier<int>(0);
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: ValueListenableBuilder<int>(
            valueListenable: revNotifier,
            builder: (BuildContext context, int rev, Widget? _) => Stack(
              children: <Widget>[
                Positioned.fromRect(
                  rect: const Rect.fromLTWH(120, 140, 160, 60),
                  child: overlay.buildOverlay(context, controller, makeSnap(rev)),
                ),
              ],
            ),
          ),
        ),
      ),
    );

    // Secondary-click opens menu + 2 accessory OverlayEntry widgets.
    final gesture = await tester.startGesture(
      const Offset(180, 170),
      kind: PointerDeviceKind.mouse,
      buttons: kSecondaryMouseButton,
    );
    await gesture.up();
    await tester.pumpAndSettle();

    expect(find.text('Reply'), findsOneWidget);
    final ignorePointers = tester.widgetList<IgnorePointer>(find.byType(IgnorePointer)).toList();
    // One interactive accessory (ignoring: false) and one passive accessory (ignoring: true).
    expect(ignorePointers.where((w) => !w.ignoring).length, greaterThanOrEqualTo(1));
    expect(ignorePointers.where((w) => w.ignoring).length, greaterThanOrEqualTo(1));
    expect(
      dispatched.where((e) => e.table == ContextMenuTable.key && e.event == ContextMenuTable.eventDidOpen),
      hasLength(1),
    );

    // Bumping dismissRevision closes the menu & accessories and emits WillClose + DidClose.
    revNotifier.value = 1;
    await tester.pumpAndSettle();

    expect(find.text('Reply'), findsNothing);
    expect(
      dispatched.where((e) => e.table == ContextMenuTable.key && e.event == ContextMenuTable.eventWillClose),
      hasLength(1),
    );
    expect(
      dispatched.where((e) => e.table == ContextMenuTable.key && e.event == ContextMenuTable.eventDidClose),
      hasLength(1),
    );
    controller.dispose();
    revNotifier.dispose();
  });

  testWidgets('dismissRevision does not pop an unrelated top route and dispose cleans up open menu',
      (WidgetTester tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 500, 400));
    final trigger = b.node(const Rect.fromLTWH(120, 140, 160, 60), parent: root);
    final tree = b.tree();
    final triggerId = tree.s.nodeId(trigger);

    final dispatched = <RuntimeEvent>[];
    final controller = NvSceneCanvasController(
      scene: tree.s,
      resources: _MapResources(const <int, ({Key64 kind, Uint8List bytes})>{}),
    )..onEvent = dispatched.add;

    const spec = NvContextMenuSpec(
      title: 'Message',
      items: <NvContextMenuItem>[
        NvContextMenuItem.action(id: 1, title: 'Reply'),
      ],
    );

    const overlay = NvContextMenuFlutterOverlay();
    final revNotifier = ValueNotifier<int>(0);
    final mountedNotifier = ValueNotifier<bool>(true);
    final navKey = GlobalKey<NavigatorState>();

    await tester.pumpWidget(
      MaterialApp(
        navigatorKey: navKey,
        home: Scaffold(
          body: ValueListenableBuilder<bool>(
            valueListenable: mountedNotifier,
            builder: (BuildContext context, bool showTrigger, Widget? _) {
              if (!showTrigger) return const SizedBox.shrink();
              return ValueListenableBuilder<int>(
                valueListenable: revNotifier,
                builder: (BuildContext context, int rev, Widget? _) => Stack(
                  children: <Widget>[
                    Positioned.fromRect(
                      rect: const Rect.fromLTWH(120, 140, 160, 60),
                      child: overlay.buildOverlay(
                        context,
                        controller,
                        NvContextMenuOverlaySnapshot(
                          nodeId: triggerId,
                          rect: const Rect.fromLTWH(120, 140, 160, 60),
                          textStyle: const NvTextStyle(),
                          visible: true,
                          disabled: false,
                          zOrder: 1,
                          spec: spec,
                          deferred: NvContextMenuDeferred.empty,
                          label: 'Message menu',
                          pointerEventsNone: false,
                          dismissRevision: rev,
                        ),
                      ),
                    ),
                  ],
                ),
              );
            },
          ),
        ),
      ),
    );

    // 1. Open menu, then push an unrelated route on top; dismissRevision must remove ONLY the menu.
    final g1 = await tester.startGesture(
      const Offset(180, 170),
      kind: PointerDeviceKind.mouse,
      buttons: kSecondaryMouseButton,
    );
    await g1.up();
    await tester.pumpAndSettle();
    expect(find.text('Reply'), findsOneWidget);

    navKey.currentState!.push<void>(
      MaterialPageRoute<void>(builder: (_) => const Scaffold(body: Text('Unrelated Page'))),
    );
    await tester.pumpAndSettle();
    expect(find.text('Unrelated Page'), findsOneWidget);

    revNotifier.value = 1;
    await tester.pumpAndSettle();
    expect(find.text('Unrelated Page'), findsOneWidget);
    expect(tester.takeException(), isNull);

    navKey.currentState!.pop();
    await tester.pumpAndSettle();
    expect(find.text('Reply'), findsNothing);

    // 2. Re-open menu and unmount the trigger while open; menu dismisses cleanly without build error.
    final g2 = await tester.startGesture(
      const Offset(180, 170),
      kind: PointerDeviceKind.mouse,
      buttons: kSecondaryMouseButton,
    );
    await g2.up();
    await tester.pumpAndSettle();
    expect(find.text('Reply'), findsOneWidget);

    mountedNotifier.value = false;
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    expect(find.text('Reply'), findsNothing);
    expect(
      dispatched.where((e) => e.table == ContextMenuTable.key && e.event == ContextMenuTable.eventDidClose),
      hasLength(2),
    );

    controller.dispose();
    revNotifier.dispose();
    mountedNotifier.dispose();
  });

  testWidgets('small inline submenu renders horizontal row, medium renders 2-up, and iconColor tints icons',
      (WidgetTester tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 500, 400));
    final trigger = b.node(const Rect.fromLTWH(40, 40, 160, 60), parent: root);
    final tree = b.tree();
    final triggerId = tree.s.nodeId(trigger);

    final dispatched = <RuntimeEvent>[];
    final controller = NvSceneCanvasController(
      scene: tree.s,
      resources: _MapResources(const <int, ({Key64 kind, Uint8List bytes})>{}),
    )..onEvent = dispatched.add;

    // Packed engine Rgba: r | g<<8 | b<<16 | a<<24.
    const int packedBlue = 0x25 | (0x63 << 8) | (0xEB << 16) | (0xFF << 24);
    const int packedTeal = 0x0D | (0x94 << 8) | (0x88 << 16) | (0xFF << 24);
    const int packedAmber = 0xD9 | (0x77 << 8) | (0x06 << 16) | (0xFF << 24);

    const spec = NvContextMenuSpec(
      title: 'Asset',
      items: <NvContextMenuItem>[
        NvContextMenuItem.submenu(
          id: 100,
          title: 'Quick',
          options: nvSubmenuOptDisplayInline,
          preferredElementSize: NvMenuElementSize.small,
          children: <NvContextMenuItem>[
            NvContextMenuItem.action(id: 1, title: 'Pin', icon: 'pin.fill', iconColor: packedBlue),
            NvContextMenuItem.action(id: 11, title: 'Copy', icon: 'doc.on.doc', iconColor: packedTeal),
            NvContextMenuItem.action(id: 13, title: 'Share', icon: 'square.and.arrow.up'),
          ],
        ),
        NvContextMenuItem.submenu(
          id: 101,
          title: 'Grid',
          options: nvSubmenuOptDisplayInline,
          preferredElementSize: NvMenuElementSize.medium,
          children: <NvContextMenuItem>[
            NvContextMenuItem.action(id: 21, title: 'One', icon: 'star'),
            NvContextMenuItem.action(id: 22, title: 'Two', icon: 'heart'),
            NvContextMenuItem.action(id: 23, title: 'Three', icon: 'clock'),
          ],
        ),
        NvContextMenuItem.action(
          id: 30,
          title: 'Details',
          icon: 'doc.text',
          iconColor: packedAmber,
        ),
      ],
    );

    const overlay = NvContextMenuFlutterOverlay();
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: Stack(
            children: <Widget>[
              Positioned.fromRect(
                rect: const Rect.fromLTWH(40, 40, 160, 60),
                child: Builder(
                  builder: (BuildContext context) => overlay.buildOverlay(
                    context,
                    controller,
                    NvContextMenuOverlaySnapshot(
                      nodeId: triggerId,
                      rect: const Rect.fromLTWH(40, 40, 160, 60),
                      textStyle: const NvTextStyle(),
                      visible: true,
                      disabled: false,
                      zOrder: 1,
                      spec: spec,
                      deferred: NvContextMenuDeferred.empty,
                      label: 'Asset menu',
                      pointerEventsNone: false,
                    ),
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );

    final g = await tester.startGesture(
      const Offset(100, 70),
      kind: PointerDeviceKind.mouse,
      buttons: kSecondaryMouseButton,
    );
    await g.up();
    await tester.pumpAndSettle();

    // Small inline submenu renders Pin, Copy, Share in a single horizontal row.
    expect(find.byType(NvCompactActionGroupEntry), findsNWidgets(2));
    final pinCenter = tester.getCenter(find.text('Pin'));
    final copyCenter = tester.getCenter(find.text('Copy'));
    final shareCenter = tester.getCenter(find.text('Share'));
    expect((pinCenter.dy - copyCenter.dy).abs(), lessThan(2.0));
    expect((copyCenter.dy - shareCenter.dy).abs(), lessThan(2.0));
    expect(pinCenter.dx, lessThan(copyCenter.dx));
    expect(copyCenter.dx, lessThan(shareCenter.dx));

    // Medium inline submenu renders 2-up rows (One & Two side-by-side, Three on second row).
    final oneCenter = tester.getCenter(find.text('One'));
    final twoCenter = tester.getCenter(find.text('Two'));
    final threeCenter = tester.getCenter(find.text('Three'));
    expect((oneCenter.dy - twoCenter.dy).abs(), lessThan(2.0));
    expect(oneCenter.dx, lessThan(twoCenter.dx));
    expect(threeCenter.dy, greaterThan(oneCenter.dy + 20.0));

    // Unpacked Rgba iconColor applied to both compact tile icons and standard row icons.
    final icons = tester.widgetList<Icon>(find.byType(Icon)).toList();
    expect(
      icons.any((ic) => ic.icon == Icons.push_pin_outlined && ic.color == const Color(0xFF2563EB)),
      isTrue,
    );
    expect(
      icons.any((ic) => ic.icon == Icons.content_copy_outlined && ic.color == const Color(0xFF0D9488)),
      isTrue,
    );
    expect(
      icons.any((ic) => ic.icon == Icons.description_outlined && ic.color == const Color(0xFFD97706)),
      isTrue,
    );

    // Tapping a compact tile dispatches its action ID and closes the menu.
    await tester.tap(find.text('Copy'));
    await tester.pumpAndSettle();
    expect(
      dispatched.any(
        (e) =>
            e.table == ContextMenuTable.key &&
            e.event == ContextMenuTable.eventAction &&
            e.rawPayload != null &&
            e.rawPayload!.isNotEmpty &&
            e.rawPayload!.first == 11,
      ),
      isTrue,
    );
    controller.dispose();
  });

  testWidgets('accessories animate per NvAccessoryTransition + delay and apply stretched Rect dimensions',
      (WidgetTester tester) async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 500, 400));
    final trigger = b.node(const Rect.fromLTWH(100, 150, 220, 60), parent: root);
    final accSlide = b.node(const Rect.fromLTWH(-10000, 0, 80, 32), parent: root);
    final accNone = b.node(const Rect.fromLTWH(-10000, 40, 80, 28), parent: root);
    final tree = b.tree();
    final triggerId = tree.s.nodeId(trigger);
    final accSlideId = tree.s.nodeId(accSlide);
    final accNoneId = tree.s.nodeId(accNone);

    final controller = NvSceneCanvasController(
      scene: tree.s,
      resources: _MapResources(const <int, ({Key64 kind, Uint8List bytes})>{}),
    );

    final spec = NvContextMenuSpec(
      title: 'Actions',
      accessories: <NvContextMenuAccessory>[
        NvContextMenuAccessory(
          nodeId: accSlideId,
          location: NvAccessoryLocation.preview,
          edge: NvAccessoryEdge.top,
          alignment: NvAccessoryAlignment.stretchTarget,
          interactive: true,
          transition: NvAccessoryTransition.slide,
          transitionDelayMs: 60,
        ),
        NvContextMenuAccessory(
          nodeId: accNoneId,
          location: NvAccessoryLocation.preview,
          edge: NvAccessoryEdge.bottom,
          alignment: NvAccessoryAlignment.stretchScreen,
          interactive: false,
          transition: NvAccessoryTransition.none,
          transitionDelayMs: 0,
        ),
      ],
      items: const <NvContextMenuItem>[
        NvContextMenuItem.action(id: 1, title: 'Open'),
      ],
    );

    const overlay = NvContextMenuFlutterOverlay();
    final revNotifier = ValueNotifier<int>(0);
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: ValueListenableBuilder<int>(
            valueListenable: revNotifier,
            builder: (BuildContext context, int rev, Widget? _) => Stack(
              children: <Widget>[
                Positioned.fromRect(
                  rect: const Rect.fromLTWH(100, 150, 220, 60),
                  child: overlay.buildOverlay(
                    context,
                    controller,
                    NvContextMenuOverlaySnapshot(
                      nodeId: triggerId,
                      rect: const Rect.fromLTWH(100, 150, 220, 60),
                      textStyle: const NvTextStyle(),
                      visible: true,
                      disabled: false,
                      zOrder: 1,
                      spec: spec,
                      deferred: NvContextMenuDeferred.empty,
                      label: 'Stretched menu',
                      pointerEventsNone: false,
                      dismissRevision: rev,
                    ),
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );

    final g = await tester.startGesture(
      const Offset(180, 180),
      kind: PointerDeviceKind.mouse,
      buttons: kSecondaryMouseButton,
    );
    await g.up();
    // One frame mounts the menu's navigator, the next the menu and its accessories.
    await tester.pump();
    await tester.pump();

    // Two accessory surfaces mounted: slide uses SlideTransition + FadeTransition at 0.0 during delay;
    // none renders immediately without FadeTransition/SlideTransition inside its surface.
    final surfaces = find.byType(NvAccessorySurface);
    expect(surfaces, findsNWidgets(2));
    final slideFinder = surfaces.at(0);
    final noneFinder = surfaces.at(1);

    expect(find.descendant(of: slideFinder, matching: find.byType(SlideTransition)), findsOneWidget);
    final slideFade = tester.widget<FadeTransition>(
      find.descendant(of: slideFinder, matching: find.byType(FadeTransition)),
    );
    expect(slideFade.opacity.value, closeTo(0.0, 0.01));
    expect(find.descendant(of: noneFinder, matching: find.byType(FadeTransition)), findsNothing);

    // Advance past 60ms delay + 200ms motion animation -> opacity reaches 1.0.
    await tester.pump(const Duration(milliseconds: 80));
    await tester.pumpAndSettle();
    expect(slideFade.opacity.value, closeTo(1.0, 0.01));

    // Verify stretched Rect widths from nvComputeAccessoryRects are applied to the OverlayEntry boxes.
    final slideRect = tester.getRect(slideFinder);
    final noneRect = tester.getRect(noneFinder);
    expect(slideRect.width, closeTo(220.0, 1.0));
    expect(slideRect.height, closeTo(32.0, 1.0));
    // Default test surface width is 800 logical px minus 2 * 8px viewport margin = 784px.
    final overlaySize = tester.getSize(find.byType(Scaffold));
    expect(noneRect.width, closeTo(overlaySize.width - 2.0 * nvContextMenuViewportMargin, 1.0));
    expect(noneRect.height, closeTo(28.0, 1.0));

    // Dismiss cleanly before teardown.
    revNotifier.value = 1;
    await tester.pumpAndSettle();
    expect(find.byType(NvAccessorySurface), findsNothing);
    controller.dispose();
    revNotifier.dispose();
  });
}
