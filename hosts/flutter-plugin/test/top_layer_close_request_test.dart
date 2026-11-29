// Close requests on the live runtime + kitchen sink ([INV:close-request-single-path]): `Escape` and
// system Back are forwarded as a root `KeyDown`; the runtime closes the overlay that owns the
// request; the host consumes the key iff the `close_target` scene fact is non-zero and never sends `close`.
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nve_flutter/nve_flutter.dart';

import 'src/live_runtime.dart';

/// Raw `NodeId` of the live node whose `DebugId.test_id` is [testId], or `0`.
int _byTestId(NveCanvasController c, String testId) => c.withTree((t) {
      final table = t.s.findTable(DebugIdTable.key);
      for (var i = 1; i < t.s.nodeCapacity; i++) {
        final r = t.s.rowOf(table, i);
        if (r >= 0 && t.s.str(table!, r, DebugIdTable.testId) == testId) {
          return t.s.nodeId(i);
        }
      }
      return 0;
    });

void main() {
  late NveCanvasController c;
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

  Iterable<String> keyDowns() => seen.where((e) => e.interaction == NveInteractionEvent.keyDown).map((e) => e.key);
  bool sentClose() => seen.any((e) => e.isCustom && e.name == 'close');

  Future<void> openModal(WidgetTester tester) async {
    final opener = _byTestId(c, 'ks-shortcut-modal-open');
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

    await openModal(tester);
    final modal = c.closeRequestTarget.value;
    seen.clear();
    expect(await tester.sendKeyEvent(LogicalKeyboardKey.escape), isTrue, reason: 'the open modal consumes Escape');
    await settle(tester, c);
    expect(keyDowns(), ['Escape']);
    expect(sentClose(), isFalse, reason: 'the host never sends close; the runtime routes the request');
    expect(c.closeRequestTarget.value, 0, reason: 'the runtime closed modal ${modal.toRadixString(16)}');
    expect(c.withTree((t) => t.s.overlays.topLayerState(modal)), nveTopLayerStateHidden,
        reason: 'keep_mounted: the closed modal stays alive, hidden');
  });

  testWidgets('system Back pops the route iff no overlay owns the request, forwarding GoBack', (tester) async {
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
    expect(sentClose(), isFalse);
    expect(c.closeRequestTarget.value, 0, reason: 'the runtime closed the modal');
    expect(find.byType(NveCanvasView), findsOneWidget, reason: 'the route stayed');

    seen.clear();
    await navigator.currentState!.maybePop(); // what `WidgetsApp.didPopRoute` does for system Back
    await tester.pumpAndSettle();
    expect(keyDowns(), isEmpty, reason: 'nothing open: the system handles Back');
    expect(find.byType(NveCanvasView), findsNothing, reason: 'the route popped');
  });
}
