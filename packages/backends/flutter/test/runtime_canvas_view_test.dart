// Live `libnv_runtime` + kitchen-sink app through NvCanvasController / NvCanvasView: layout at
// the widget size, painting, semantics, taps, wheel and drag scrolling, and teardown.
// Libraries: see `src/live_runtime.dart`.
import 'dart:ffi' as ffi;
import 'dart:typed_data';

import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart' show LogicalKeyboardKey;
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/live_runtime.dart';

/// Every text of the published scene in slot order.
String _texts(NvSceneTree t) {
  final table = t.s.findTable(TextTable.key);
  return [
    for (var i = 1; i < t.s.nodeCapacity; i++)
      if (t.s.rowOf(table, i) case final r when r >= 0) t.s.str(table!, r, TextTable.text),
  ].join('\u0000');
}

Rect _surfaceBounds(NvSceneTree t, int i) {
  // A horizontal scroll strip lays out its offscreen tabs beyond the surface.
  var r = t.visualRect(i);
  var parent = t.s.indexOf(t.s.parentId(i));
  for (var depth = 0; parent > 0 && depth < t.s.nodeCapacity; depth++) {
    if (t.scrollAxes(parent) == NvScrollAxes.horizontal && t.clipsChildren(parent)) {
      r = r.intersect(t.visualRect(parent));
    }
    parent = t.s.indexOf(t.s.parentId(parent));
  }
  return r;
}

Widget _widgetsHost(Widget child) => WidgetsApp(
  color: const Color(0xFF101820),
  builder: (context, _) => child,
);

class _PairClient extends NvSceneCanvasController {
  _PairClient(this.session)
      : super(scene: (SceneBuilder()..node(Offset.zero & liveSurface)).build(), resources: InMemorySceneResources());

  @override
  final RuntimeSession session;
  (String, String)? credentials;

  @override
  bool get isPairConnected => credentials != null;
  @override
  void pair(String uri, {String token = ''}) => credentials = (uri, token);
  @override
  void unpair() => credentials = null;
}

void main() {
  late NvCanvasController c;

  setUp(() => c = openKitchenSink());

  tearDown(() {
    if (!c.isDisposed) {
      c.dispose();
    }
  });

  testWidgets('only horizontal scrolling excuses a card wider than the surface', (tester) async {
    final b = SceneBuilder();
    final scroller = b.node(Offset.zero & liveSurface);
    final card = b.node(Rect.fromLTWH(0, 80, liveSurface.width + 40, 80), parent: scroller);
    b
      ..bits(visualShape, scroller, VisualTable.overflowY, NvOverflow.hidden)
      ..bits(scrollShape, scroller, ScrollTable.axes, NvScrollAxes.vertical);
    expect(_surfaceBounds(b.tree(), card).width, liveSurface.width + 40);
    b
      ..bits(visualShape, scroller, VisualTable.overflowX, NvOverflow.hidden)
      ..bits(scrollShape, scroller, ScrollTable.axes, NvScrollAxes.horizontal);
    expect(_surfaceBounds(b.tree(), card).width, liveSurface.width);
  });

  testWidgets('lays out at the widget size, paints, and exposes semantics', (tester) async {
    final semantics = tester.ensureSemantics();
    await tester.pumpWidget(liveHost(c));
    await settle(tester, c);
    expect(c.frameCount, greaterThan(0));
    expect(tester.getSize(canvasSurface), liveSurface);
    expect(c.withTree((t) => t.rectOf(t.root)), Offset.zero & liveSurface);
    final (live, right, firstText) = c.withTree((t) {
      var n = 0, maxRight = 0.0;
      String? text;
      final textTable = t.s.findTable(TextTable.key);
      for (var i = 1; i < t.s.nodeCapacity; i++) {
        if (!t.s.isLive(i)) {
          continue;
        }
        n++;
        final r = _surfaceBounds(t, i);
        if (!r.isEmpty && r.right > maxRight) maxRight = r.right;
        final row = t.s.rowOf(textTable, i);
        if (text == null && row >= 0 && !t.isDisplayNone(i)) {
          final s = t.s.str(textTable!, row, TextTable.text).trim();
          text = s.isEmpty ? null : s;
        }
      }
      return (n, maxRight, text);
    });
    expect(live, greaterThan(10));
    expect(right, lessThanOrEqualTo(liveSurface.width + 0.5), reason: 'runtime laid out at the widget width');
    expect(firstText, isNotNull);

    final labels = <String>[];
    void walk(SemanticsNode n) {
      labels.add(n.label);
      n.visitChildren((k) {
        walk(k);
        return true;
      });
    }

    walk(tester.getSemantics(canvasSurface));
    expect(labels.where((l) => l.isNotEmpty).length, greaterThan(3));
    expect(labels.any((l) => l.contains(firstText!)), isTrue, reason: '"$firstText" in $labels');
    semantics.dispose();
  });

  testWidgets('taps dispatch press events and wheel / drag scroll the container', (tester) async {
    final seen = <RuntimeEvent>[];
    c.onEvent = seen.add;
    await tester.pumpWidget(liveHost(c));
    await settle(tester, c);

    // Use a stable action. The first pressable in scene order may open a drawer or change tabs.
    final button = liveNode(c, 'ks-counter-inc');
    final target = (await revealInGallery(tester, c, 'ks-counter-inc')).center;
    expect((Offset.zero & liveSurface).contains(target), isTrue);
    expect(c.withTree((t) => t.eventMask(t.s.indexOf(button)) & NvInteractionEventSet.press), isNot(0));
    expect(c.session.hitTest(target.dx, target.dy), isNotNull, reason: 'runtime hit-test agrees');
    expect(liveText(c, 'ks-counter-value'), 'Count: 0');
    seen.clear();
    // Idle for 2 s: the first tick after it must not advance animations by the wall-clock gap.
    await tester.pump(const Duration(seconds: 2));
    final before = c.withTree(_texts);
    final framesBefore = c.frameCount;
    await tester.tapAt(target);
    await tester.pump(const Duration(milliseconds: 16));
    expect(c.lastFrameDelta, lessThanOrEqualTo(NvCanvasController.maxFrameDelta));
    await settle(tester, c);
    expect(c.focusedNodeId, button);
    expect(liveText(c, 'ks-counter-value'), 'Count: 1');
    // The canvas sends only untargeted raw samples: the core resolves the target, `Press`, slop.
    // Press focus stays host-side, so Focus/Blur events are the only non-raw events on `onEvent`.
    expect(seen.map((e) => e.interaction), containsAllInOrder([NvInteractionEvent.pointerDown, NvInteractionEvent.pointerUp]));
    final nonFocus = seen.where((e) => e.interaction != NvInteractionEvent.focus && e.interaction != NvInteractionEvent.blur);
    expect(nonFocus.every((e) => e.isRawPointer && e.nodeId == 0), isTrue, reason: 'raw samples only, never a host Press');
    expect(c.withTree(_texts), isNot(before), reason: 'a tap reaches the app (core Press) and changes the painted text');
    final down = seen.firstWhere((e) => e.interaction == NvInteractionEvent.pointerDown);
    expect(down.pointerType, nvPointerTypeTouch, reason: 'tapAt is a touch contact');
    expect(down.pointerId, isNot(0), reason: 'the Flutter pointer id is forwarded');
    expect(down.pointerExt, isNotNull, reason: 'touch carries its pressure / contact size');

    // An OS cancel is forwarded as a raw cancel (the core sends the app W3C pointercancel, no Press).
    seen.clear();
    final textBeforeCancel = c.withTree(_texts);
    final cancelled = TestPointer(7, PointerDeviceKind.touch);
    await tester.sendEventToBinding(cancelled.down(target));
    await tester.sendEventToBinding(cancelled.cancel());
    await settle(tester, c);
    expect(seen.map((e) => e.interaction), [NvInteractionEvent.pointerDown, NvInteractionEvent.pointerCancel]);
    expect(c.focusedNodeId, button);
    expect(c.withTree(_texts), textBeforeCancel, reason: 'a cancelled contact never presses');
    expect(c.frameCount, greaterThan(framesBefore));
    expect(() => c.sendCommand('bad', {'v': Object()}), throwsArgumentError);

    final scroller = liveNode(c, 'ks-main-scroll');
    final at = c.withTree((t) {
      final i = t.s.indexOf(scroller);
      expect(t.contentSize(i).height, greaterThan(t.rectOf(i).height + 50));
      return t.visualRect(i).center;
    });
    expect(c.scrollableAt(at), scroller);
    double shiftY() => c.withTree((t) => t.scrollShift(t.s.indexOf(scroller)).dy);

    seen.clear();
    final beforeWheel = shiftY();
    final pointer = TestPointer(1, PointerDeviceKind.mouse);
    await tester.sendEventToBinding(pointer.hover(at));
    await tester.sendEventToBinding(pointer.scroll(const Offset(0, 80)));
    await settle(tester, c);
    final afterWheel = shiftY();
    expect(afterWheel, closeTo(beforeWheel + 80, 0.5), reason: 'wheel scroll published as a visual shift');
    expect(seen.map((e) => e.interaction), contains(NvInteractionEvent.wheel));

    // A touch drag past the slop: the core gesture arena scrolls the chain (no host slop / scroll).
    final textBeforeDrag = c.withTree(_texts);
    final drag = await tester.startGesture(at);
    await drag.moveBy(const Offset(0, -30));
    await drag.moveBy(const Offset(0, -30));
    await drag.up();
    await settle(tester, c);
    expect(shiftY(), greaterThan(afterWheel), reason: 'drag past slop scrolls content up');
    expect(c.withTree(_texts), textBeforeDrag, reason: 'a drag is no tap');

    await tester.sendEventToBinding(pointer.scroll(const Offset(0, -1e6)));
    await settle(tester, c);
    expect(shiftY(), 0, reason: 'clamped back to the top');

    final trackpad = TestPointer(2, PointerDeviceKind.trackpad);
    await tester.sendEventToBinding(trackpad.panZoomStart(at));
    await tester.sendEventToBinding(trackpad.panZoomUpdate(at, pan: const Offset(0, -40)));
    await tester.sendEventToBinding(trackpad.panZoomUpdate(at, pan: const Offset(0, -90)));
    await tester.sendEventToBinding(trackpad.panZoomEnd());
    await settle(tester, c);
    expect(shiftY(), closeTo(90, 0.5), reason: 'two-finger trackpad pan scrolls by the pan distance');
  });

  testWidgets('runtime hooks: resource payloads, props, and emitted-event draining', (tester) async {
    final emitted = <RuntimeEvent>[];
    c.onAppEvent = emitted.add;
    await tester.pumpWidget(liveHost(c));
    await settle(tester, c);

    // Every responsive `style_rules` resource the kitchen sink publishes resolves through
    // `resources` while the scene is held, and rejects mismatched expected kinds.
    final styleRulesKind = ResponsiveTable.styleRulesResourceKind;
    final otherKind = constId('nv.res.other_kind');
    final payloads = c.withTree((t) {
      final table = t.s.findTable(ResponsiveTable.key);
      final sizes = <int>[];
      for (var row = 0; table != null && row < table.rowCount; row++) {
        final id = table.resource(row, ResponsiveTable.styleRules);
        if (id != 0) {
          sizes.add(c.resources.payload(id, expectedKind: styleRulesKind)?.length ?? -1);
          expect(c.resources.payload(id, expectedKind: otherKind), isNull);
        }
      }
      expect(c.resources.payload(0, expectedKind: styleRulesKind), isNull);
      return sizes;
    });
    expect(payloads, isNotEmpty, reason: 'kitchen sink publishes style rules');
    expect(payloads.every((n) => n > 0), isTrue, reason: '$payloads');
    expect(() => c.resources.payload(1, expectedKind: styleRulesKind), throwsStateError,
        reason: 'borrowed: only inside withTree');

    expect(c.setProps(const {'unknown': 1}), isFalse, reason: 'unknown props change nothing');
    c.tick();
    expect(emitted, isEmpty, reason: 'the kitchen sink emits no host events');
    expect(c.lastError, isNull);
  });

  testWidgets('viewport refuses degenerate pixel ratios; state and hot-patch helpers', (tester) async {
    await tester.pumpWidget(liveHost(c));
    await settle(tester, c);
    final frames = c.frameCount;
    for (final dpr in [double.nan, double.infinity, 0.0, -2.0]) {
      c.setViewport(const Size(200, 200), dpr);
    }
    await settle(tester, c);
    expect(c.frameCount, frames, reason: 'degenerate DPRs never reach the runtime');
    final snapshot = c.session.snapshotState();
    c.restoreState(snapshot);
    await settle(tester, c);
    expect(c.frameCount, greaterThan(frames), reason: 'restore schedules the re-render tick');
    expect(() => c.applyHotPatch(Uint8List(4)), throwsA(isA<RuntimeException>()), reason: 'malformed NV_HOT_PATCH');
  });

  testWidgets('a painter swap disposes only an owned painter', (tester) async {
    final custom = NvScenePainter();
    Widget host(NvScenePainter? p) => Directionality(
        textDirection: TextDirection.ltr, child: NvCanvasView(controller: c, painter: p));
    await tester.pumpWidget(host(null));
    final render = tester.renderObject<RenderNvCanvas>(canvasSurface);
    final owned = render.painter;
    expect(owned.isDisposed, isFalse);
    await tester.pumpWidget(host(custom));
    expect(owned.isDisposed, isTrue, reason: 'replaced owned painter was disposed');
    expect(render.painter, same(custom));
    expect(custom.isDisposed, isFalse);
    await tester.pumpWidget(host(null));
    expect(custom.isDisposed, isFalse, reason: 'caller-owned painter is never disposed by view');
    final fresh = render.painter;
    expect(fresh, isNot(anyOf(same(custom), same(owned))), reason: 'fresh owned painter');
    await settle(tester, c);
    await tester.pumpWidget(const SizedBox());
    expect(fresh.isDisposed, isTrue, reason: 'owned painter disposed on unmount');
    custom.dispose();
  });

  testWidgets('NvCanvasView updates tablePainters/layerPainters in place and disposes owned painter on unmount', (tester) async {
    final pA = _StubTablePainter('a');
    final tableRepaint = ChangeNotifier();
    final pB = _StubTablePainter('b', repaint: tableRepaint);
    final repaint = ChangeNotifier();
    final lA = _StubLayerPainter('la', repaint: repaint);

    Widget host({List<NvTablePainter>? tablePainters, List<NvTableLayerPainter>? layerPainters}) =>
        Directionality(
          textDirection: TextDirection.ltr,
          child: NvCanvasView(controller: c, tablePainters: tablePainters, layerPainters: layerPainters),
        );

    await tester.pumpWidget(host(tablePainters: [pA]));
    final render = tester.renderObject<RenderNvCanvas>(canvasSurface);
    final owned = render.painter;
    expect(owned.tablePainters, [pA]);
    expect(owned.layerPainters, isEmpty);
    expect(render.alwaysNeedsCompositing, isFalse);

    // Updating tablePainters/layerPainters keeps the owned NvScenePainter instance (preserving caches)
    // and binds both table and layer repaint listenables.
    await tester.pumpWidget(host(tablePainters: [pA, pB], layerPainters: [lA]));
    expect(render.painter, same(owned), reason: 'owned painter updated in place without cache thrashing');
    expect(owned.tablePainters, [pA, pB]);
    expect(owned.layerPainters, [lA]);
    expect(render.alwaysNeedsCompositing, isTrue);
    expect(owned.isDisposed, isFalse);
    expect(render.debugNeedsPaint, isFalse);
    tableRepaint.notifyListeners();
    expect(render.debugNeedsPaint, isTrue, reason: 'NvTablePainter.repaint schedules RenderNvCanvas paint');
    await tester.pump();
    expect(render.debugNeedsPaint, isFalse);

    // Unmount disposes the owned painter and unsubscribes repaint listenables cleanly.
    await tester.pumpWidget(const SizedBox());
    expect(owned.isDisposed, isTrue);
    tableRepaint.dispose();
    repaint.dispose();
  });

  testWidgets('NvPairedSurface edits both fields and submits Pair in a WidgetsApp', (tester) async {
    await tester.binding.setSurfaceSize(const Size(320, 600));
    addTearDown(() => tester.binding.setSurfaceSize(null));
    final boundary = GlobalKey();
    await tester.pumpWidget(_widgetsHost(RepaintBoundary(key: boundary, child: NvPairedSurface(controller: c))));
    await captureLive(tester, boundary, 'pair-compact');
    expect(tester.takeException(), isNull);
    final fields = find.byType(EditableText);
    expect(fields, findsNWidgets(2));
    await tester.tap(fields.first);
    await tester.pump();
    expect(tester.testTextInput.isVisible, isTrue);
    await tester.enterText(fields.first, 'not-a-url');
    await tester.tap(fields.last);
    await tester.pump();
    await tester.enterText(fields.last, 'test token');
    final token = tester.widget<EditableText>(fields.last);
    expect(token.controller.text, 'test token');
    expect(token.obscureText, isTrue);
    await tester.tap(find.text('Pair'));
    await tester.pump();
    // The real runtime rejects malformed URIs synchronously, before any connection attempt.
    expect(find.textContaining('pair_connect'), findsOneWidget);
    expect(c.isPairConnected, isFalse);
    expect(tester.takeException(), isNull);
    await tester.pumpWidget(const SizedBox());
    expect(() => token.focusNode.addListener(() {}), throwsFlutterError);
    expect(() => token.controller.addListener(() {}), throwsFlutterError);
  });

  testWidgets('compact RTL pairing supports large text, keyboard disconnect and reconnect', (tester) async {
    final client = _PairClient(c.session);
    addTearDown(client.dispose);
    final boundary = GlobalKey();
    await tester.binding.setSurfaceSize(const Size(320, 240));
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.pumpWidget(_widgetsHost(MediaQuery(
      data: const MediaQueryData(size: Size(320, 240), platformBrightness: Brightness.dark,
          textScaler: TextScaler.linear(2)),
      child: Directionality(textDirection: TextDirection.rtl, child: RepaintBoundary(
        key: boundary, child: NvPairedSurface(controller: client, initialUri: ' nv://pair ', initialToken: ' test '),
      )),
    )));
    expect(tester.takeException(), isNull);
    await tester.ensureVisible(find.text('Pair'));
    await tester.tap(find.text('Pair'));
    await tester.pump();
    expect(client.credentials, ('nv://pair', 'test'));
    final fields = find.byType(EditableText);
    expect(tester.widgetList<EditableText>(fields).every((field) => field.readOnly), isTrue);
    await tester.ensureVisible(find.text('Disconnect'));
    await tester.pump();
    await captureLive(tester, boundary, 'pair-compact-rtl');
    expect(Focus.of(tester.element(find.text('Disconnect'))).hasPrimaryFocus, isTrue);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pump();
    expect(client.isPairConnected, isFalse);
    expect(tester.widgetList<EditableText>(fields).every((field) => !field.readOnly), isTrue);
    await tester.ensureVisible(find.text('Pair'));
    await tester.tap(find.text('Pair'));
    await tester.pump();
    expect(client.credentials, ('nv://pair', 'test'));
    expect(tester.takeException(), isNull);
  });

  testWidgets('NvPairedSurface forwards tablePainters, layerPainters, and explicit painter cleanly', (tester) async {
    final pA = _StubTablePainter('pairA');
    final lA = _StubLayerPainter('pairLayer');
    await tester.pumpWidget(_widgetsHost(NvPairedSurface(controller: c, tablePainters: [pA], layerPainters: [lA])));
    final render = tester.renderObject<RenderNvCanvas>(canvasSurface);
    final owned = render.painter;
    expect(owned.tablePainters, [pA]);
    expect(owned.layerPainters, [lA]);

    final explicit = NvScenePainter(tablePainters: [pA]);
    await tester.pumpWidget(_widgetsHost(NvPairedSurface(controller: c, painter: explicit)));
    expect(owned.isDisposed, isTrue, reason: 'previous owned painter disposed on swap to explicit painter');
    expect(render.painter, same(explicit));

    await tester.pumpWidget(const SizedBox());
    expect(explicit.isDisposed, isFalse, reason: 'explicit painter stays caller-owned on unmount');
    explicit.dispose();
  });

  testWidgets('app-emitted events reach onAppEvent; a disposing listener stops delivery', (tester) async {
    final f = NvCanvasController.open(
      runtimeLibrary: runtimeLib('NV_RUNTIME_LIB', 'nv_runtime'),
      app: ffi.DynamicLibrary.open(runtimeLib('NV_HOST_FIXTURE_APP_LIB', 'nativeview_host_fixture_app')),
    );
    final seen = <RuntimeEvent>[];
    f.onAppEvent = seen.add;
    expect(f.setProps(const {'count': 2}), isTrue);
    f.tick();
    expect(seen.map((e) => e.name).toList(), ['props']);
    expect(seen.single.value, {'count': 1, 'keys': ['count'], 'ok': true, 'ratio': 0.5});
    seen.clear();
    expect(f.setProps(const {'malformed': true}), isTrue);
    f.tick();
    expect(seen.map((e) => e.name).toList(), ['malformed', 'props']);
    expect(seen[0].isCustom, isTrue);
    expect(seen[0].value, isNull, reason: 'invalid NvBinValue payload decodes to null');
    expect(seen[0].data, [0xFF], reason: 'raw malformed payload bytes are preserved');
    expect(seen[1].value, {'count': 1, 'keys': ['malformed'], 'ok': true, 'ratio': 0.5});

    seen.clear();
    f.onAppEvent = (e) {
      seen.add(e);
      f.dispose();
    };
    expect(f.setProps(const {'malformed': true, 'stop': 1}), isTrue);
    expect(f.tick(), isFalse, reason: 'disposed by the listener mid-delivery');
    expect(seen.map((e) => e.name).toList(), ['malformed'], reason: 'delivery stops at disposal');
    expect(seen.single.value, isNull);
    expect(seen.single.data, [0xFF]);
    expect(f.isDisposed, isTrue);
  });

  testWidgets('a throwing onAppEvent listener never hides the published frame', (tester) async {
    final f = NvCanvasController.open(
      runtimeLibrary: runtimeLib('NV_RUNTIME_LIB', 'nv_runtime'),
      app: ffi.DynamicLibrary.open(runtimeLib('NV_HOST_FIXTURE_APP_LIB', 'nativeview_host_fixture_app')),
    );
    var notified = 0;
    f
      ..setViewport(const Size(100, 100), 1)
      ..addListener(() => notified++)
      ..onAppEvent = (_) => throw StateError('listener bug');
    final framesBefore = f.frameCount;
    final frameIdBefore = f.session.metrics().frameId;
    expect(f.setProps(const {'count': 3}), isTrue);
    expect(f.tick, throwsStateError, reason: 'the listener error propagates');
    final published = f.session.metrics().frameId != frameIdBefore;
    expect(published, isTrue, reason: 'the viewport + props tick publishes a frame');
    expect(f.frameCount, framesBefore + 1, reason: 'the frame is counted despite the throw');
    expect(notified, 1, reason: 'painters are notified despite the throw');
    f.dispose();
  });

  testWidgets('a drag the core gesture arena consumes wins over an enclosing Flutter ListView', (tester) async {
    final outer = ScrollController();
    addTearDown(outer.dispose);
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: ListView(controller: outer, children: [
        SizedBox.fromSize(size: liveSurface, child: NvCanvasView(controller: c)),
        const SizedBox(height: 2000),
      ]),
    ));
    await settle(tester, c);
    final (scroller, at) = c.withTree((t) {
      for (var i = 1; i < t.s.nodeCapacity; i++) {
        if (t.s.isLive(i) && t.isScrollContainer(i) && !t.isDisplayNone(i)) {
          final r = t.visualRect(i).intersect(Offset.zero & liveSurface);
          if (!r.isEmpty && t.contentSize(i).height > t.rectOf(i).height + 50) {
            return (t.s.nodeId(i), r.center);
          }
        }
      }
      return (0, Offset.zero);
    });
    expect(scroller, isNot(0));
    final drag = await tester.startGesture(at);
    for (var i = 0; i < 6; i++) {
      await drag.moveBy(const Offset(0, -12));
      await tester.pump(const Duration(milliseconds: 16));
    }
    await drag.up();
    await settle(tester, c);
    expect(c.withTree((t) => t.scrollShift(t.s.indexOf(scroller)).dy), greaterThan(0),
        reason: 'the NV scroll container under the finger scrolled');
    expect(outer.offset, 0, reason: 'the canvas won the Flutter arena once the core consumed the drag');
  });

  testWidgets('hit_outset expands pointer taps without shifting layout in Kitchen Sink Overlays', (tester) async {
    const wide = Size(1280, 900);
    await tester.binding.setSurfaceSize(wide);
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.pumpWidget(liveHost(c, size: wide));
    await settle(tester, c);

    // Navigate to Overlays.
    final navCenter = c.withTree((t) => t.visualRect(liveSlot(t, 'ks-nav-overlays')).center);
    await tester.tapAt(navCenter);
    await settle(tester, c);

    await revealInGallery(tester, c, 'ks-hit-outset');
    final (plainId, outsetId, plainRect, outsetRect) = c.withTree((t) {
      final p = liveSlot(t, 'ks-hit-plain');
      final o = liveSlot(t, 'ks-hit-outset');
      return (t.s.nodeId(p), t.s.nodeId(o), t.visualRect(p), t.visualRect(o));
    });
    expect(plainId, isNot(0));
    expect(outsetId, isNot(0));
    expect((plainRect.width - outsetRect.width).abs(), lessThanOrEqualTo(1.0));
    expect((plainRect.height - outsetRect.height).abs(), lessThanOrEqualTo(1.0));

    final plainMiss = Offset(plainRect.left - 8, plainRect.center.dy);
    final outsetHit = Offset(outsetRect.left - 8, outsetRect.center.dy);
    final outsetMiss = Offset(outsetRect.left - 16, outsetRect.center.dy);

    expect(c.pressHit(plainMiss), isNot(plainId), reason: '8px outside plain button misses');
    expect(c.pressHit(outsetHit), outsetId, reason: '8px outside hit-outset-3 (12px ring) hits');
    expect(c.pressHit(outsetMiss), isNot(outsetId), reason: '16px outside hit-outset-3 misses');

    await tester.tapAt(plainMiss);
    await settle(tester, c);
    expect(liveText(c, 'ks-hit-plain-count'), 'Presses: 0');

    await tester.tapAt(outsetHit);
    await settle(tester, c);
    expect(liveText(c, 'ks-hit-outset-count'), 'Presses: 1');

    await tester.tapAt(outsetMiss);
    await settle(tester, c);
    expect(liveText(c, 'ks-hit-outset-count'), 'Presses: 1');
  });

  testWidgets('controller swap and disposal tear down cleanly', (tester) async {
    await tester.pumpWidget(liveHost(c));
    await settle(tester, c);
    final other = NvCanvasController.open(runtimeLibrary: runtimeLib('NV_RUNTIME_LIB', 'nv_runtime'));
    await tester.pumpWidget(liveHost(other));
    await settle(tester, other);
    expect(other.withTree((t) => t.root), -1, reason: 'no app attached: empty frame');
    c.dispose();
    await tester.pump();
    await tester.pumpWidget(const SizedBox());
    other.dispose();
    expect(other.isDisposed, isTrue);
    expect(other.pressHit(Offset.zero), isNull);
    other.scheduleTick();
    expect(other.tick(), isFalse);
  });
}

final class _StubTablePainter extends NvTablePainter {
  _StubTablePainter(String name, {this.repaint}) : tableKey = constId('test.stub.$name');

  @override
  final Key64 tableKey;

  @override
  final Listenable? repaint;

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {}
}

final class _StubLayerPainter implements NvTableLayerPainter {
  _StubLayerPainter(String name, {this.repaint}) : tableKey = constId('test.stub.layer.$name');

  @override
  final Key64 tableKey;

  @override
  final Listenable? repaint;

  @override
  void paintLayer(PaintingContext context, NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {}
}
