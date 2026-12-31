// Close requests on the live runtime + kitchen sink ([INV:close-request-single-path]): `Escape` and
// system Back are forwarded as plain key DOWN + UP to the focused node (else the root); the runtime
// closes the overlay that owns the request; the host consumes the press when the overlay or the app takes it,
// and never sends `close` itself.
import 'dart:typed_data';

import 'package:flutter/gestures.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/live_runtime.dart';
import 'src/support.dart';

class _LayoutController extends NvSceneCanvasController {
  _LayoutController(this.frames) : super(scene: frames.first, resources: InMemorySceneResources());

  List<SceneReader> frames;

  @override
  void setViewport(Size size, double devicePixelRatio) {
    for (final frame in frames) {
      publish(frame, notify: false);
    }
  }
}

// SceneBuilder only authors overlay close targets. A handler can own Back with no overlays.
SceneReader _handlerOnly() => SceneReader(
  expectedSchema: const Key64(0, 0), schemaHash: const Key64(0, 0), frameId: const Key64(1, 0),
  nodeCapacity: 0, rows: Uint32List(0), rects: Float32List(0), textSlab: Uint8List(0),
  childrenSlab: Uint32List(0), dirtyIndices: Uint32List(0), removedIds: Uint32List(0),
  facts: sceneFactEntries(backHandler: 1),
);

void main() {
  group('live runtime', _runtimeTests);

  testWidgets('layout publishes only the last Back state after first layout and resizes', (tester) async {
    final b = SceneBuilder();
    const rect = Rect.fromLTWH(0, 0, 200, 200);
    final root = b.node(rect);
    final idle = b.build();
    final modal = b.node(rect, parent: root);
    b
      ..attach(overlayShape, modal)
      ..overlay(modal, rect, flags: nvOverlayFlagModal | nvOverlayFlagCloseOnEscape)
      ..closeTarget = modal;
    final open = b.build();
    final c = _LayoutController([idle, open, idle, open]);
    addTearDown(c.dispose);
    final changes = <(SchedulerPhase, Object)>[];
    void record(Object value) => changes.add((tester.binding.schedulerPhase, value));
    c.closeRequestTarget.addListener(() => record(c.closeRequestTarget.value));
    c.interceptsBack.addListener(() => record(c.interceptsBack.value));

    const after = SchedulerPhase.postFrameCallbacks;
    Future<void> resize(double width, int target, bool intercepts, List<Object> expected) async {
      changes.clear();
      await tester.pumpWidget(liveHost(c, size: Size(width, 300)));
      expect(tester.takeException(), isNull);
      expect(c.closeRequestTarget.value, target);
      expect(c.interceptsBack.value, intercepts);
      expect(changes, [for (final value in expected) (after, value)]);
      await tester.pump();
      expect(tester.widget<PopScope<Object?>>(find.byType(PopScope<Object?>)).canPop, !intercepts);
      expect(tester.takeException(), isNull);
    }

    await resize(300, modal, true, [modal, true]);
    c.frames = [idle];
    await resize(320, 0, false, [0, false]);
    c.frames = [open, _handlerOnly()];
    await resize(340, 0, true, [true]);
    c.frames = [idle, open];
    await resize(360, modal, true, [modal]);
  });

  testWidgets('synchronous publish supersedes pending layout and disposal cancels notification', (tester) async {
    final idle = (SceneBuilder()..node(const Rect.fromLTWH(0, 0, 200, 200))).build();
    final c = FakeNvCanvasController(idle);
    final seen = <bool>[];
    c.interceptsBack.addListener(() => seen.add(c.interceptsBack.value));
    c.publish(_handlerOnly(), notify: false);
    c.publish(idle);
    expect(seen, isEmpty);
    c.publish(_handlerOnly());
    expect(seen, [true]);
    await tester.pump();
    expect(seen, [true]);
    c.publish(idle, notify: false);
    c.dispose();
    await tester.pump();
    expect(tester.takeException(), isNull);
    expect(seen, [true]);
  });

  test('an in-memory canvas adopts its first close target and releases its Back notifier', () {
    final b = SceneBuilder();
    const rect = Rect.fromLTWH(0, 0, 200, 200);
    final root = b.node(rect);
    final modal = b.node(rect, parent: root);
    b
      ..attach(overlayShape, modal)
      ..overlay(modal, rect, flags: nvOverlayFlagModal | nvOverlayFlagCloseOnEscape)
      ..closeTarget = modal;
    final controller = FakeNvCanvasController(b.build());
    expect(controller.closeRequestTarget.value, modal);
    expect(controller.interceptsBack.value, isTrue);
    b.closeTarget = 0;
    controller.publish(b.build());
    expect(controller.closeRequestTarget.value, 0);
    expect(controller.interceptsBack.value, isFalse);
    final back = controller.interceptsBack;
    controller.dispose();
    expect(() => back.addListener(() {}), throwsFlutterError);
  });
}

void _runtimeTests() {
  late NvCanvasController c;
  final seen = <RuntimeEvent>[];

  setUp(() {
    c = openKitchenSink()..onEvent = seen.add;
    seen.clear();
  });

  tearDown(() {
    if (!c.isDisposed) {
      c.dispose();
    }
  });

  Iterable<String> keyDowns() => seen.where((e) => e.interaction == NvInteractionEvent.keyDown).map((e) => e.key);
  Iterable<String> keyUps() => seen.where((e) => e.interaction == NvInteractionEvent.keyUp).map((e) => e.key);
  Iterable<int> keyTargets() => seen
      .where((e) => e.interaction == NvInteractionEvent.keyDown || e.interaction == NvInteractionEvent.keyUp)
      .map((e) => e.nodeId);
  bool sentClose() => seen.any((e) => e.isCustom && e.name == 'close');

  Future<void> openModal(WidgetTester tester) async {
    final opener = liveNode(c, 'ks-shortcut-modal-open');
    expect(opener, isNot(0), reason: 'kitchen sink mounts the scoped-modal opener');
    c.dispatch([RuntimeEvent.press(opener, 1, 1)]);
    await settle(tester, c);
    expect(c.closeRequestTarget.value, isNot(0), reason: 'the open modal owns the close request');
  }

  testWidgets('Escape is forwarded as a key and consumed only while an overlay owns the request', (tester) async {
    await tester.pumpWidget(liveHost(c, autofocus: true));
    await settle(tester, c);
    expect(c.closeRequestTarget.value, 0);
    seen.clear();
    expect(await tester.sendKeyEvent(LogicalKeyboardKey.escape), isFalse, reason: 'nothing open: not consumed');
    expect(keyDowns(), ['Escape'], reason: 'still forwarded to the app');
    expect(keyUps(), ['Escape'], reason: 'paired with its UP');
    expect(keyTargets(), everyElement(rootNodeId), reason: 'nothing focused: the root');

    await openModal(tester);
    final modal = c.closeRequestTarget.value;
    seen.clear();
    expect(await tester.sendKeyEvent(LogicalKeyboardKey.escape), isTrue, reason: 'the open modal consumes Escape');
    await settle(tester, c);
    expect(keyDowns(), ['Escape']);
    expect(sentClose(), isFalse, reason: 'the host never sends close; the runtime routes the request');
    expect(c.closeRequestTarget.value, 0, reason: 'the runtime closed modal ${modal.toRadixString(16)}');
    expect(c.withTree((t) => t.s.overlays.topLayerState(modal)), nvTopLayerStateHidden,
        reason: 'keep_mounted: the closed modal stays alive, hidden');
  });

  testWidgets('system Back closes the modal, then pops when the app passes GoBack through', (tester) async {
    final navigator = GlobalKey<NavigatorState>();
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: Navigator(
        key: navigator,
        onGenerateRoute: (_) => PageRouteBuilder<void>(pageBuilder: (_, __, ___) => const SizedBox()),
      ),
    ));
    navigator.currentState!.push(PageRouteBuilder<void>(pageBuilder: (_, __, ___) => liveHost(c)));
    await settle(tester, c);
    await openModal(tester);
    seen.clear();
    await navigator.currentState!.maybePop(); // what `WidgetsApp.didPopRoute` does for system Back
    await settle(tester, c);
    expect(keyDowns(), ['GoBack'], reason: 'blocked pop forwards GoBack');
    expect(keyUps(), ['GoBack'], reason: 'as a whole press');
    expect(sentClose(), isFalse);
    expect(c.closeRequestTarget.value, 0, reason: 'the runtime closed the modal');
    expect(find.byType(NvCanvasView), findsOneWidget, reason: 'the route stayed');

    expect(c.withTree((t) => t.s.facts.backHandler), isNot(0));
    expect(c.interceptsBack.value, isTrue);
    seen.clear();
    await navigator.currentState!.maybePop();
    await tester.pumpAndSettle();
    expect(keyDowns(), ['GoBack'], reason: 'the app gets first refusal even without a modal');
    expect(keyUps(), ['GoBack']);
    expect(sentClose(), isFalse);
    expect(find.byType(NvCanvasView), findsNothing, reason: 'the route popped');

    // With neither a handler nor a modal there is no interception or synthetic key pair.
    final empty = NvCanvasController.open(runtimeLibrary: runtimeLib('NV_RUNTIME_LIB', 'nv_runtime'))..onEvent = seen.add;
    addTearDown(empty.dispose);
    navigator.currentState!.push(PageRouteBuilder<void>(pageBuilder: (_, __, ___) => liveHost(empty)));
    await settle(tester, empty);
    expect(find.byType(NvCanvasView), findsOneWidget);
    expect(empty.interceptsBack.value, isFalse);
    seen.clear();
    await navigator.currentState!.maybePop();
    await tester.pumpAndSettle();
    expect(keyDowns(), isEmpty, reason: 'nothing open: the system handles Back');
    expect(keyUps(), isEmpty);
    expect(find.byType(NvCanvasView), findsNothing, reason: 'the route popped');
  });

  testWidgets('a primary press focuses its node, which then gets the close keys first', (tester) async {
    await tester.pumpWidget(liveHost(c, autofocus: true));
    await settle(tester, c);
    final opener = liveNode(c, 'ks-shortcut-modal-open');
    expect(opener, isNot(0));
    final openerAt = c.withTree((t) => t.visualRect(t.s.indexOf(opener))).center;

    // A secondary press neither focuses nor activates.
    seen.clear();
    final secondary = await tester.startGesture(openerAt, kind: PointerDeviceKind.mouse, buttons: kSecondaryMouseButton);
    await secondary.up();
    await settle(tester, c);
    expect(c.focusedNodeId, 0, reason: 'only a primary press moves focus');
    expect(seen.where((e) => e.interaction == NvInteractionEvent.focus), isEmpty);
    expect(seen.where((e) => e.interaction == NvInteractionEvent.press), isEmpty, reason: 'a click is button 0 only');

    // Open the modal without a prior focused opener -> modal open traps focus into its first focusable.
    await openModal(tester);
    final button = liveNode(c, 'ks-shortcut-modal-close');
    expect(button, isNot(0), reason: 'the modal mounts its close button');
    expect(c.focusedNodeId, isNot(0), reason: 'opening a modal traps focus inside it');
    final at = c.withTree((t) => t.visualRect(t.s.indexOf(button))).center;

    // Clear focus, then verify that a mouse focuses the button on the way down (cancelled: no press, modal stays open).
    c.reportFocus(c.focusedNodeId, focused: false);
    await settle(tester, c);
    seen.clear();
    final press = await tester.startGesture(at, kind: PointerDeviceKind.mouse);
    await press.cancel();
    await settle(tester, c);
    expect(c.focusedNodeId, button, reason: 'the nearest focusable ancestor-or-self of the hit');
    expect(seen.where((e) => e.interaction == NvInteractionEvent.focus).map((e) => e.nodeId), [button]);
    expect(c.closeRequestTarget.value, isNot(0));

    // Escape DOWN reaches the focused button, not the root; the press stays consumed through its
    // UP although the DOWN closed the modal, whose hidden button no longer holds focus.
    seen.clear();
    expect(await tester.sendKeyDownEvent(LogicalKeyboardKey.escape), isTrue);
    await settle(tester, c);
    expect(c.closeRequestTarget.value, 0, reason: 'the runtime closed the modal on the unconsumed DOWN');
    expect(await tester.sendKeyUpEvent(LogicalKeyboardKey.escape), isTrue, reason: 'the UP follows its DOWN');
    expect(keyDowns(), ['Escape']);
    expect(keyUps(), ['Escape']);
    expect(keyTargets(), [button, opener]);
    expect(c.focusedNodeId, opener, reason: 'the app names where the focus goes back to (previous_focus)');
    expect(sentClose(), isFalse);
  });

  testWidgets('opening a modal traps focus into it and closing via Escape restores its opener', (tester) async {
    await tester.pumpWidget(liveHost(c, autofocus: true));
    await settle(tester, c);
    final opener = liveNode(c, 'ks-shortcut-modal-open');
    expect(opener, isNot(0));

    // Focus the opener before opening the modal.
    c.reportFocus(opener, focused: true);
    await settle(tester, c);
    expect(c.focusedNodeId, opener);

    // Opening the modal traps focus into the modal's first focusable control.
    seen.clear();
    c.dispatch([RuntimeEvent.press(opener, 1, 1)]);
    await settle(tester, c);
    expect(c.closeRequestTarget.value, isNot(0));
    final modalFocus = c.focusedNodeId;
    expect(modalFocus, isNot(0));
    expect(modalFocus, isNot(opener), reason: 'focus trapped inside modal, off the inert opener');
    expect(c.withTree((t) => t.s.overlays.inActiveLayer(modalFocus)), isTrue);

    // Closing the modal via Escape restores focus to the opener and dispatches Focus on it.
    seen.clear();
    expect(await tester.sendKeyEvent(LogicalKeyboardKey.escape), isTrue);
    await settle(tester, c);
    expect(c.closeRequestTarget.value, 0);
    expect(c.focusedNodeId, opener, reason: 'closing modal restores focus to its opener');
    expect(seen.any((e) => e.interaction == NvInteractionEvent.focus && e.nodeId == opener), isTrue);
  });

  testWidgets('Tab traverses focus with NO_WRAP exit blur and traps inside an open modal', (tester) async {
    await tester.pumpWidget(liveHost(c, autofocus: true));
    await settle(tester, c);
    // Walk to the last focusable via runtime policy, then verify Tab exits cleanly and blurs it.
    final last = c.session.focusTraverse(0, nvFocusDirLast).target;
    expect(last, isNot(0));
    c.reportFocus(last, focused: true);
    await settle(tester, c);
    expect(c.focusedNodeId, last);
    seen.clear();
    expect(await tester.sendKeyEvent(LogicalKeyboardKey.tab), isFalse,
        reason: 'Tab at boundary outside modal yields focus under NO_WRAP');
    expect(c.focusedNodeId, 0, reason: 'exiting surface clears tracked focus');
    expect(seen.any((e) => e.interaction == NvInteractionEvent.blur && e.nodeId == last), isTrue,
        reason: 'exiting surface emits Blur for the previously focused node');

    // Inside a modal, Tab stays trapped even past the last focusable in the modal.
    await openModal(tester);
    final modalLast = c.session.focusTraverse(0, nvFocusDirLast).target;
    expect(modalLast, isNot(0));
    c.reportFocus(modalLast, focused: true);
    await settle(tester, c);
    seen.clear();
    expect(await tester.sendKeyEvent(LogicalKeyboardKey.tab), isTrue,
        reason: 'Tab inside an open modal is trapped and never escapes');
    expect(c.focusedNodeId, isNot(0), reason: 'focus stays inside the modal');
  });
}
