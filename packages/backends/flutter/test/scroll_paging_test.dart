import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter/src/scroll_paging.dart';

import 'src/support.dart';

/// Pure-Dart test controller driving the real [NvScrollPagingCoordinator] and [NvCanvasView]
/// through [SceneBuilder] scenes (zero native `.dylib` dependency).
final class _PagingTestController extends ChangeNotifier implements NvCanvasController {
  _PagingTestController({
    required this.paging,
    required this.listenSnap,
    this.listenPrepare = false,
    this.disabled = false,
    this.ancestorDisabled = false,
    this.axes = NvScrollAxes.vertical,
    this.requestedSeq = 0,
    this.includeNonPagingSibling = false,
  }) {
    _rebuildScene();
    coordinator = NvScrollPagingCoordinator(NvScrollPagingHost(
      isDisposed: () => _disposed,
      isAbsorbingFrame: () => _absorbing,
      hasScheduledTick: () => _tickPending,
      withTree: withTree,
      scrollBy: _scrollBy,
      dispatch: dispatch,
      tick: tick,
      nowUs: () => 1_000,
    ));
    NvScrollPagingCoordinator.attach(this, coordinator);
  }

  late final NvScrollPagingCoordinator coordinator;
  bool paging;
  bool listenSnap;
  bool listenPrepare;
  bool disabled;
  bool ancestorDisabled;
  int axes;
  int requestedSeq;
  bool includeNonPagingSibling;
  int epoch = 1;
  void Function(RuntimeEvent event)? onDispatched;
  void Function()? onTick;

  late int scrollerId;
  int? siblingScrollerId;
  late SceneReader _scene;
  Offset scrollOffset = Offset.zero;
  bool _disposed = false;
  bool _absorbing = false;
  bool _tickPending = false;
  Offset? _dragLast;

  final List<RuntimeEvent> dispatched = <RuntimeEvent>[];
  final ValueNotifier<int> _close = ValueNotifier<int>(0);
  final ValueNotifier<int> _focused = ValueNotifier<int>(0);

  void _rebuildScene() {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 300, 300));
    final parent = b.node(const Rect.fromLTWH(0, 0, 300, 300), parent: root);
    scrollerId = b.node(const Rect.fromLTWH(0, 0, 200, 200), parent: parent);
    b.node(const Rect.fromLTWH(0, 0, 600, 600), parent: scrollerId);
    b.bits(scrollShape, scrollerId, ScrollTable.axes, axes);
    b.bits(scrollShape, scrollerId, ScrollTable.paging, paging ? 1 : 0);
    b.bits(scrollShape, scrollerId, ScrollTable.requestedScrollSeq, requestedSeq);
    final mask = NvScrollEventSet.scroll |
        (listenSnap ? NvScrollEventSet.snap : 0) |
        (listenPrepare ? NvScrollEventSet.prepare : 0);
    b.events(scrollShape, scrollerId, ScrollTable.eventsWord, mask);
    if (ancestorDisabled) {
      b.bits(interactionShape, parent, InteractionTable.disabled, 1);
    }
    if (disabled) {
      b.bits(interactionShape, scrollerId, InteractionTable.disabled, 1);
    }
    if (includeNonPagingSibling) {
      final sib = b.node(const Rect.fromLTWH(210, 0, 90, 200), parent: parent);
      siblingScrollerId = sib;
      b.node(const Rect.fromLTWH(0, 0, 90, 600), parent: sib);
      b.bits(scrollShape, sib, ScrollTable.axes, NvScrollAxes.vertical);
      b.bits(scrollShape, sib, ScrollTable.paging, 0);
      b.events(scrollShape, sib, ScrollTable.eventsWord, NvScrollEventSet.scroll);
    }
    b.scrollOffset(scrollerId, scrollOffset.dx, scrollOffset.dy);
    _scene = b.build(sceneEpoch: epoch);
  }

  (double, double) _clampScroll(double x, double y) {
    final allowX = axes == NvScrollAxes.horizontal || axes == NvScrollAxes.both;
    final allowY = axes == NvScrollAxes.vertical || axes == NvScrollAxes.both;
    return (
      allowX ? x.clamp(0.0, 400.0).toDouble() : scrollOffset.dx,
      allowY ? y.clamp(0.0, 400.0).toDouble() : scrollOffset.dy,
    );
  }

  (double, double) _scrollBy(int nodeId, double dx, double dy) {
    final (nx, ny) = _clampScroll(scrollOffset.dx + dx, scrollOffset.dy + dy);
    scrollOffset = Offset(nx, ny);
    _rebuildScene();
    return (nx, ny);
  }

  void programmaticSeek(Offset offset) {
    requestedSeq++;
    scrollOffset = offset;
    _rebuildScene();
    _absorb();
  }

  void _absorb() {
    _absorbing = true;
    try {
      coordinator.syncAfterFrame();
    } finally {
      _absorbing = false;
    }
    if (!_disposed) coordinator.flushDeferredDragSettle();
    if (!_disposed) notifyListeners();
  }

  List<RuntimeEvent> get snapEvents =>
      dispatched.where((e) => e.scrollEvent == NvScrollEvent.snap).toList();

  int _frames = 0;
  @override
  int get frameCount => _frames;
  @override
  bool get isDisposed => _disposed;
  @override
  bool get isAbsorbingFrame => _absorbing;
  @override
  bool get isPairConnected => false;
  @override
  bool get dispatchIsSynchronous => true;
  @override
  ValueListenable<int> get closeRequestTarget => _close;
  @override
  final ValueNotifier<bool> interceptsBack = ValueNotifier<bool>(false);
  @override
  ValueListenable<int> get focusedNode => _focused;
  @override
  int get focusedNodeId => _focused.value;
  @override
  String? get defaultFontFamily => null;
  @override
  NvSceneResources get resources => InMemorySceneResources(const <int, (Key64, Uint8List)>{});

  @override
  T withTree<T>(T Function(NvSceneTree tree) read) => read(NvSceneTree(_scene));

  @override
  void dispatch(List<RuntimeEvent> events) {
    if (_disposed) return;
    dispatched.addAll(events);
    if (onDispatched case final cb?) {
      for (final e in events) {
        cb(e);
      }
    }
  }

  @override
  int dispatchPointer(RuntimeEvent sample) {
    if (_disposed) return 0;
    coordinator.onPointerSample(sample);
    dispatched.add(sample);
    final kind = sample.interaction;
    if (kind == NvInteractionEvent.pointerDown) {
      _dragLast = Offset(sample.x, sample.y);
      return nvPointerOutcomeClaimed;
    }
    if (kind == NvInteractionEvent.pointerMove && _dragLast != null) {
      final delta = _dragLast! - Offset(sample.x, sample.y);
      _dragLast = Offset(sample.x, sample.y);
      if (!disabled && !ancestorDisabled) {
        final (nx, ny) = _clampScroll(scrollOffset.dx + delta.dx, scrollOffset.dy + delta.dy);
        scrollOffset = Offset(nx, ny);
        _rebuildScene();
      }
      _tickPending = true;
      return nvPointerOutcomeConsumed;
    }
    if (kind == NvInteractionEvent.pointerUp || kind == NvInteractionEvent.pointerCancel) {
      _dragLast = null;
      _tickPending = true;
      return nvPointerOutcomeConsumed;
    }
    return 0;
  }

  @override
  bool dispatchWheel(int nodeId, Offset delta, {int timestampUs = 0}) {
    if (_disposed || nodeId == 0) return false;
    coordinator.beforeWheel();
    dispatched.add(RuntimeEvent.wheel(nodeId, delta.dx, delta.dy, timestampUs: timestampUs));
    if (disabled || ancestorDisabled) {
      coordinator.afterWheel(nodeId, consumed: false);
      return false;
    }
    if (nodeId == siblingScrollerId) {
      _tickPending = true;
      coordinator.afterWheel(nodeId, consumed: true);
      return true;
    }
    final (nx, ny) = _clampScroll(scrollOffset.dx + delta.dx, scrollOffset.dy + delta.dy);
    final moved = (nx - scrollOffset.dx).abs() > 0.5 || (ny - scrollOffset.dy).abs() > 0.5;
    scrollOffset = Offset(nx, ny);
    _rebuildScene();
    _tickPending = true;
    coordinator.afterWheel(nodeId, consumed: moved);
    return moved;
  }

  @override
  int? scrollableAt(Offset point) => withTree((t) {
        final i = t.deepestAt(point, t.isScrollContainer);
        return i == null ? null : t.s.nodeId(i);
      });

  @override
  bool tick([double dtSeconds = 0]) {
    if (_disposed) return false;
    _tickPending = false;
    _frames++;
    onTick?.call();
    _absorb();
    return true;
  }

  @override
  void dispose() {
    _disposed = true;
    coordinator.reset();
    _close.dispose();
    _focused.dispose();
    super.dispose();
  }

  @override
  void setViewport(Size size, double devicePixelRatio) {}
  @override
  void setGestureSettings({required double touchSlop}) {}
  @override
  void setReducedMotion(bool reduced) {}
  @override
  int? pressHit(Offset point) => 0;
  @override
  void focusOnPress(int hit) {}
  @override
  void reportFocus(int nodeId, {required bool focused}) {}
  @override
  bool isBlockedByModalBackdrop(Offset point) => false;
  @override
  bool traverseFocus({required bool reverse, int flags = nvFocusTraverseNoWrap | nvFocusTraverseScrollIntoView}) => false;
  @override
  bool forwardCloseKey(String key, {String code = '', required bool down, bool repeat = false}) => false;
  @override
  bool forwardCloseKeyPress(String key, {String code = ''}) => false;
  @override
  bool forwardKey(String key, String code,
          {required bool down, int modifiers = 0, bool composing = false, int keyCode = 0}) =>
      false;
  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

Widget _host(NvCanvasController c) => Directionality(
      textDirection: TextDirection.ltr,
      child: Align(
        alignment: Alignment.topLeft,
        child: SizedBox(width: 300, height: 300, child: NvCanvasView(controller: c)),
      ),
    );

void main() {
  testWidgets('user wheel and touch drag on paging container snap to page boundary and emit scrollSnap', (tester) async {
    final c = _PagingTestController(paging: true, listenSnap: true);
    addTearDown(() {
      if (!c.isDisposed) c.dispose();
    });
    await tester.pumpWidget(_host(c));

    // 1. Wheel scroll to mid-page (y = 140) -> debounces 60ms -> snaps to 200 and emits scrollSnap.
    final mouse = TestPointer(1, PointerDeviceKind.mouse);
    await tester.sendEventToBinding(mouse.hover(const Offset(50, 50)));
    await tester.sendEventToBinding(mouse.scroll(const Offset(0, 140)));
    expect(c.coordinator.hasPendingTimer, isTrue);
    expect(c.snapEvents, isEmpty, reason: 'must not snap before settle debounce elapses');

    await tester.pump(const Duration(milliseconds: 80));
    expect(c.coordinator.hasPendingTimer, isFalse);
    expect(c.scrollOffset.dy, closeTo(200.0, 0.5));
    expect(c.snapEvents, hasLength(1));
    expect(c.snapEvents.single.nodeId, c.scrollerId);
    expect(c.snapEvents.single.y, closeTo(200.0, 0.5));
    expect(c.snapEvents.single.width, closeTo(600.0, 0.5));
    expect(c.snapEvents.single.height, closeTo(600.0, 0.5));

    // 2. Touch drag from y=200 by +130 (to 330) -> pointerUp + tick settles immediately to 400.
    c.dispatched.clear();
    final drag = await tester.startGesture(const Offset(50, 180));
    await drag.moveBy(const Offset(0, -130));
    await drag.up();
    c.tick();
    expect(c.scrollOffset.dy, closeTo(400.0, 0.5));
    expect(c.snapEvents, hasLength(1));
    expect(c.snapEvents.single.y, closeTo(400.0, 0.5));

    // 3. Trackpad pan-zoom settles immediately on PointerPanZoomEndEvent.
    c.dispatched.clear();
    final trackpad = TestPointer(2, PointerDeviceKind.trackpad);
    await tester.sendEventToBinding(trackpad.panZoomStart(const Offset(50, 50)));
    await tester.sendEventToBinding(trackpad.panZoomUpdate(const Offset(50, 50), pan: const Offset(0, 140)));
    await tester.sendEventToBinding(trackpad.panZoomEnd());
    expect(c.coordinator.hasPendingTimer, isFalse);
    expect(c.scrollOffset.dy, closeTo(200.0, 0.5));
    expect(c.snapEvents, hasLength(1));
    expect(c.snapEvents.single.y, closeTo(200.0, 0.5));

    // 4. Horizontal paging container snaps along x axis.
    final horiz = _PagingTestController(paging: true, listenSnap: true, axes: NvScrollAxes.horizontal);
    addTearDown(() { if (!horiz.isDisposed) horiz.dispose(); });
    await tester.pumpWidget(_host(horiz));
    await tester.sendEventToBinding(mouse.scroll(const Offset(130, 0)));
    await tester.pump(const Duration(milliseconds: 80));
    expect(horiz.scrollOffset.dx, closeTo(200.0, 0.5));
    expect(horiz.snapEvents, hasLength(1));
    expect(horiz.snapEvents.single.x, closeTo(200.0, 0.5));
  });

  testWidgets('programmatic requested_scroll_seq never emits scrollSnap and cancels pending debounce', (tester) async {
    final c = _PagingTestController(paging: true, listenSnap: true, requestedSeq: 1);
    addTearDown(() {
      if (!c.isDisposed) c.dispose();
    });
    await tester.pumpWidget(_host(c));

    // Direct programmatic seek leaves offset un-snapped and emits zero scrollSnap.
    c.programmaticSeek(const Offset(0, 140));
    await tester.pump(const Duration(milliseconds: 100));
    expect(c.scrollOffset.dy, closeTo(140.0, 0.5));
    expect(c.snapEvents, isEmpty);

    // Programmatic seek arriving during a wheel debounce cancels the pending settle timer.
    final mouse = TestPointer(1, PointerDeviceKind.mouse);
    await tester.sendEventToBinding(mouse.hover(const Offset(50, 50)));
    await tester.sendEventToBinding(mouse.scroll(const Offset(0, 30)));
    expect(c.coordinator.hasPendingTimer, isTrue);

    c.programmaticSeek(const Offset(0, 150));
    expect(c.coordinator.hasPendingTimer, isFalse);
    await tester.pump(const Duration(milliseconds: 100));
    expect(c.scrollOffset.dy, closeTo(150.0, 0.5));
    expect(c.snapEvents, isEmpty);
  });

  testWidgets('non-paging, unsubscribed, and disabled containers suppress scrollSnap cleanly', (tester) async {
    // 1. Paging ON + unsubscribed: snaps offset to page, emits zero scrollSnap.
    final unsub = _PagingTestController(paging: true, listenSnap: false);
    addTearDown(() { if (!unsub.isDisposed) unsub.dispose(); });
    await tester.pumpWidget(_host(unsub));
    final mouse = TestPointer(1, PointerDeviceKind.mouse);
    await tester.sendEventToBinding(mouse.hover(const Offset(50, 50)));
    await tester.sendEventToBinding(mouse.scroll(const Offset(0, 140)));
    await tester.pump(const Duration(milliseconds: 80));
    expect(unsub.scrollOffset.dy, closeTo(200.0, 0.5));
    expect(unsub.snapEvents, isEmpty);

    // 2. Paging OFF + subscribed: does not snap, emits zero scrollSnap.
    final nonPaging = _PagingTestController(paging: false, listenSnap: true);
    addTearDown(() { if (!nonPaging.isDisposed) nonPaging.dispose(); });
    await tester.pumpWidget(_host(nonPaging));
    await tester.sendEventToBinding(mouse.scroll(const Offset(0, 140)));
    await tester.pump(const Duration(milliseconds: 80));
    expect(nonPaging.scrollOffset.dy, closeTo(140.0, 0.5));
    expect(nonPaging.snapEvents, isEmpty);

    // 3. Disabled node and disabled ancestor: does not snap, emits zero scrollSnap.
    for (final (selfDis, ancDis) in [(true, false), (false, true)]) {
      final dis = _PagingTestController(paging: true, listenSnap: true, disabled: selfDis, ancestorDisabled: ancDis);
      addTearDown(() { if (!dis.isDisposed) dis.dispose(); });
      dis.scrollOffset = const Offset(0, 140);
      dis.coordinator.settleNode(dis.scrollerId);
      expect(dis.scrollOffset.dy, closeTo(140.0, 0.5));
      expect(dis.snapEvents, isEmpty);
    }
  });

  testWidgets('detach and dispose cancel pending settle timers cleanly (zero pending timers)', (tester) async {
    // 1. Unmount/detach cancels pending wheel settle timer.
    final c1 = _PagingTestController(paging: true, listenSnap: true);
    addTearDown(() { if (!c1.isDisposed) c1.dispose(); });
    await tester.pumpWidget(_host(c1));
    final mouse = TestPointer(1, PointerDeviceKind.mouse);
    await tester.sendEventToBinding(mouse.hover(const Offset(50, 50)));
    await tester.sendEventToBinding(mouse.scroll(const Offset(0, 140)));
    expect(c1.coordinator.hasPendingTimer, isTrue);

    await tester.pumpWidget(const SizedBox.shrink());
    expect(c1.coordinator.hasPendingTimer, isFalse);
    expect(c1.snapEvents, isEmpty);

    // 2. Dispose cancels pending settle timer.
    final c2 = _PagingTestController(paging: true, listenSnap: true);
    await tester.pumpWidget(_host(c2));
    await tester.sendEventToBinding(mouse.scroll(const Offset(0, 140)));
    expect(c2.coordinator.hasPendingTimer, isTrue);
    c2.dispose();
    expect(c2.coordinator.hasPendingTimer, isFalse);
    expect(c2.snapEvents, isEmpty);

    // 3. Swapping `RenderNvCanvas.controller` cancels the previous controller's pending settle timer.
    final oldCtrl = _PagingTestController(paging: true, listenSnap: true);
    final newCtrl = _PagingTestController(paging: true, listenSnap: true);
    addTearDown(() {
      if (!oldCtrl.isDisposed) oldCtrl.dispose();
      if (!newCtrl.isDisposed) newCtrl.dispose();
    });
    await tester.pumpWidget(_host(oldCtrl));
    await tester.sendEventToBinding(mouse.hover(const Offset(50, 50)));
    await tester.sendEventToBinding(mouse.scroll(const Offset(0, 140)));
    expect(oldCtrl.coordinator.hasPendingTimer, isTrue);

    await tester.pumpWidget(_host(newCtrl));
    expect(oldCtrl.coordinator.hasPendingTimer, isFalse);
    await tester.pump(const Duration(milliseconds: 100));
    expect(oldCtrl.snapEvents, isEmpty);
  });

  testWidgets('non-paging wheel sibling, no-op tick drag clear, and deferred drag post-on_scroll recheck', (tester) async {
    // 1. Wheel on a non-paging sibling does NOT schedule snap on an unrelated paging container.
    final sib = _PagingTestController(paging: true, listenSnap: true, includeNonPagingSibling: true);
    addTearDown(() { if (!sib.isDisposed) sib.dispose(); });
    await tester.pumpWidget(_host(sib));
    final mouse = TestPointer(1, PointerDeviceKind.mouse);
    await tester.sendEventToBinding(mouse.hover(const Offset(250, 50)));
    await tester.sendEventToBinding(mouse.scroll(const Offset(0, 80)));
    expect(sib.coordinator.hasPendingTimer, isFalse);
    await tester.pump(const Duration(milliseconds: 100));
    expect(sib.scrollOffset.dy, closeTo(0.0, 0.5));
    expect(sib.snapEvents, isEmpty);

    // 2. `finishTick(frameChanged: false)` clears stale `_awaitingDragSettle` after a non-scrolling tap.
    final tap = _PagingTestController(paging: true, listenSnap: true);
    addTearDown(() { if (!tap.isDisposed) tap.dispose(); });
    await tester.pumpWidget(_host(tap));
    tap.coordinator.onPointerSample(RuntimeEvent.pointer(NvInteractionEvent.pointerDown, 0, 50, 50, pointerId: 1));
    tap.coordinator.onPointerSample(RuntimeEvent.pointer(NvInteractionEvent.pointerUp, 0, 50, 50, pointerId: 1));
    tap.coordinator.finishTick(frameChanged: false);
    // Later unrelated frame shift must NOT trigger a drag settle snap.
    tap.scrollOffset = const Offset(0, 140);
    tap._rebuildScene();
    tap._absorb();
    expect(tap.scrollOffset.dy, closeTo(140.0, 0.5));
    expect(tap.snapEvents, isEmpty);

    // 3. Drag settle runs AFTER `_absorbing == false`, so `tick()` observes post-`on_scroll` scene mutations.
    final post = _PagingTestController(paging: true, listenSnap: true);
    addTearDown(() { if (!post.isDisposed) post.dispose(); });
    var pendingDisable = false;
    var tickedAfterScroll = false;
    post.onDispatched = (ev) {
      if (ev.scrollEvent == NvScrollEvent.scroll) {
        // Defer scene publication until the post-`on_scroll` `tick()` runs.
        pendingDisable = true;
      }
    };
    post.onTick = () {
      if (pendingDisable) {
        pendingDisable = false;
        post.paging = false;
        post._rebuildScene();
        tickedAfterScroll = true;
      }
    };
    await tester.pumpWidget(_host(post));
    final drag = await tester.startGesture(const Offset(50, 180));
    await drag.moveBy(const Offset(0, -130));
    await drag.up();
    post.tick();
    expect(tickedAfterScroll, isTrue, reason: 'settleNode must tick after on_scroll (outside _absorbFrame)');
    expect(post.snapEvents, isEmpty, reason: 'post-on_scroll tick disabled paging before scrollSnap');
  });

  testWidgets('wantsScrollPrepare and dispatchScrollPrepare gate on subscription, disabled state, and finite rect', (tester) async {
    final c = _PagingTestController(paging: false, listenSnap: false, listenPrepare: true);
    addTearDown(() {
      if (!c.isDisposed) c.dispose();
    });
    expect(c.withTree((t) => t.wantsScrollPrepare(t.s.indexOf(c.scrollerId))), isTrue);
    expect(c.dispatchScrollPrepare(c.scrollerId, 0.0, 200.0, 200.0, 400.0, timestampUs: 42), isTrue);
    final preps = c.dispatched.where((e) => e.scrollEvent == NvScrollEvent.prepare).toList();
    expect(preps, hasLength(1));
    expect((preps.single.nodeId, preps.single.x, preps.single.y, preps.single.width, preps.single.height),
        (c.scrollerId, 0.0, 200.0, 200.0, 400.0));
    expect(c.scrollOffset, Offset.zero, reason: 'dispatchScrollPrepare must never mutate scroll offset');

    // Non-finite / negative dimensions rejected.
    expect(c.dispatchScrollPrepare(c.scrollerId, double.nan, 0.0, 200.0, 200.0), isFalse);
    expect(c.dispatchScrollPrepare(c.scrollerId, 0.0, 0.0, -1.0, 200.0), isFalse);

    // Unsubscribed and disabled containers emit nothing.
    final unsub = _PagingTestController(paging: false, listenSnap: false, listenPrepare: false);
    addTearDown(() { if (!unsub.isDisposed) unsub.dispose(); });
    expect(unsub.withTree((t) => t.wantsScrollPrepare(t.s.indexOf(unsub.scrollerId))), isFalse);
    expect(unsub.dispatchScrollPrepare(unsub.scrollerId, 0.0, 200.0, 200.0, 400.0), isFalse);

    final dis = _PagingTestController(paging: false, listenSnap: false, listenPrepare: true, disabled: true);
    addTearDown(() { if (!dis.isDisposed) dis.dispose(); });
    expect(dis.dispatchScrollPrepare(dis.scrollerId, 0.0, 200.0, 200.0, 400.0), isFalse);
  });

  testWidgets('computeWheelLookahead walks nested cross-axis/boundary scrollers, accumulates post-wheel offset, and guards non-finite sizes', (tester) async {
    ({SceneReader scene, int outerId, int innerId}) buildNestedScene({
      required int outerAxes,
      required int innerAxes,
      Offset outerOffset = Offset.zero,
      Offset innerOffset = Offset.zero,
      Rect innerViewport = const Rect.fromLTWH(0, 0, 200, 150),
      Rect innerContent = const Rect.fromLTWH(0, 0, 600, 600),
      Rect outerContent = const Rect.fromLTWH(0, 0, 200, 1000),
    }) {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 300, 300));
      final outer = b.node(const Rect.fromLTWH(0, 0, 200, 200), parent: root);
      b.node(outerContent, parent: outer);
      b.bits(scrollShape, outer, ScrollTable.axes, outerAxes);
      b.events(scrollShape, outer, ScrollTable.eventsWord, NvScrollEventSet.scroll | NvScrollEventSet.prepare);
      b.scrollOffset(outer, outerOffset.dx, outerOffset.dy);

      final inner = b.node(innerViewport, parent: outer);
      b.node(innerContent, parent: inner);
      b.bits(scrollShape, inner, ScrollTable.axes, innerAxes);
      b.events(scrollShape, inner, ScrollTable.eventsWord, NvScrollEventSet.scroll | NvScrollEventSet.prepare);
      b.scrollOffset(inner, innerOffset.dx, innerOffset.dy);
      return (scene: b.build(), outerId: outer, innerId: inner);
    }

    final c = _PagingTestController(paging: false, listenSnap: false, listenPrepare: true);
    addTearDown(() { if (!c.isDisposed) c.dispose(); });

    // 1. Nested cross-axis scroller: vertical wheel on horizontal inner continues to vertical outer.
    var built = buildNestedScene(outerAxes: NvScrollAxes.vertical, innerAxes: NvScrollAxes.horizontal);
    c._scene = built.scene;
    final crossAxis = c.computeWheelLookahead(built.innerId, const Offset(0, 100));
    expect(crossAxis, isNotNull);
    expect(crossAxis!.id, built.outerId, reason: 'cross-axis inner scroller must delegate lookahead to outer scroller');
    expect(crossAxis.y, closeTo(100.0, 0.5), reason: 'lookahead starts from post-wheel offset (0 + 100)');
    expect(crossAxis.h, closeTo(400.0, 0.5), reason: 'viewport (200) + lookahead (200)');

    // 2. Same-frame accumulated post-wheel offset: second wheel advances from 100 -> 220 before tick.
    final secondWheel = c.computeWheelLookahead(built.innerId, const Offset(0, 120));
    expect(secondWheel, isNotNull);
    expect(secondWheel!.id, built.outerId);
    expect(secondWheel.y, closeTo(220.0, 0.5), reason: 'second wheel in same frame must accumulate post-wheel offset');
    expect(secondWheel.h, closeTo(440.0, 0.5), reason: 'viewport (200) + lookahead (240)');

    // 3. Boundary skip: inner vertical scroller already at bottom (maxY = 450) skips to outer.
    c._frames++; // reset per-frame wheel accumulator
    built = buildNestedScene(
      outerAxes: NvScrollAxes.vertical,
      innerAxes: NvScrollAxes.vertical,
      innerOffset: const Offset(0, 450),
    );
    c._scene = built.scene;
    final atBottom = c.computeWheelLookahead(built.innerId, const Offset(0, 80));
    expect(atBottom, isNotNull);
    expect(atBottom!.id, built.outerId, reason: 'inner scroller at bottom boundary must continue walking to outer');
    expect(atBottom.y, closeTo(80.0, 0.5));

    // At top (0) scrolling upward when both inner and outer are at 0 returns null (no-op spam avoided).
    c._frames++;
    built = buildNestedScene(
      outerAxes: NvScrollAxes.vertical,
      innerAxes: NvScrollAxes.vertical,
      outerOffset: Offset.zero,
      innerOffset: Offset.zero,
    );
    c._scene = built.scene;
    expect(c.computeWheelLookahead(built.innerId, const Offset(0, -80)), isNull);

    // 4. Non-scrollable inner (content == viewport) continues walking to outer.
    c._frames++;
    built = buildNestedScene(
      outerAxes: NvScrollAxes.vertical,
      innerAxes: NvScrollAxes.vertical,
      innerViewport: const Rect.fromLTWH(0, 0, 200, 150),
      innerContent: const Rect.fromLTWH(0, 0, 200, 150),
    );
    c._scene = built.scene;
    final nonScrollableInner = c.computeWheelLookahead(built.innerId, const Offset(0, 60));
    expect(nonScrollableInner, isNotNull);
    expect(nonScrollableInner!.id, built.outerId);

    // 5. Non-finite viewport/content/delta never throws from .clamp() and safely skips or returns null.
    c._frames++;
    built = buildNestedScene(
      outerAxes: NvScrollAxes.vertical,
      innerAxes: NvScrollAxes.vertical,
      innerViewport: const Rect.fromLTWH(0, 0, double.nan, 150),
    );
    c._scene = built.scene;
    final nanInner = c.computeWheelLookahead(built.innerId, const Offset(0, 60));
    expect(nanInner, isNotNull);
    expect(nanInner!.id, built.outerId, reason: 'non-finite inner viewport must safely skip to finite outer');
    expect(c.computeWheelLookahead(built.innerId, const Offset(double.nan, double.infinity)), isNull);
  });
}
