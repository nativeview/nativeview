// The Gesture Lab on a live `libnv_runtime` through NvCanvasView: Flutter pointer, touch and
// trackpad events reach the app's Rust recognizers (surface recognition: the runtime runs no
// gesture engine; the app's deadlines run on the runtime's frame clock and its custom
// recognizers read the viewport the runtime reports), and the assertions read the texts of the
// published scene. The controller ticks on a real clock, so waiting for a deadline lets real time
// pass ([elapse]).
//
// Libraries: `NV_RUNTIME_LIB` / `NV_GESTURES_SHOWCASE_LIB`, else `<repo>/target/debug` and
// `<example>/target/debug` (`cargo build -p nativeview-runtime-cdylib` and
// `cargo build --manifest-path packages/modules/gestures/example/Cargo.toml --lib`).
import 'dart:ffi' as ffi;

import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_gestures_showcase/main.dart';

/// Tall enough for all four panels in one column without scrolling the page.
const Size surface = Size(430, 2600);

List<(String, Rect)> _texts(NvSceneTree t) {
  final table = t.s.findTable(TextTable.key);
  return [
    for (var i = 1; i < t.s.nodeCapacity; i++)
      if (t.s.isLive(i) && !t.isDisplayNone(i))
        if (t.s.rowOf(table, i) case final r when r >= 0) (t.s.str(table!, r, TextTable.text), t.rectOf(i)),
  ];
}

String text(NvCanvasController c, bool Function(String) where) =>
    c.withTree((t) => _texts(t).map((e) => e.$1).firstWhere(where, orElse: () => ''));

Offset centerOf(NvCanvasController c, String label) => c.withTree((t) {
      final hit = _texts(t).where((e) => e.$1 == label).toList();
      expect(hit, isNotEmpty, reason: 'no text "$label"');
      return hit.first.$2.center;
    });

Future<void> settle(WidgetTester tester, NvCanvasController c, [int frames = 4]) async {
  for (var i = 0; i < frames; i++) {
    await tester.pump(const Duration(milliseconds: 16));
  }
  expect(c.lastError, isNull);
}

/// Lets [d] pass on the controller's real clock and the test's fake one (its tick timers), then
/// settles.
Future<void> elapse(WidgetTester tester, NvCanvasController c, Duration d) async {
  await tester.runAsync(() => Future<void>.delayed(d));
  await tester.pump(d);
  await settle(tester, c);
}

Future<TestGesture> dragBy(WidgetTester tester, Offset from, Offset by,
    {int steps = 8, int pointer = 1, PointerDeviceKind kind = PointerDeviceKind.touch, bool lift = true}) async {
  final g = await tester.startGesture(from, pointer: pointer, kind: kind);
  for (var i = 0; i < steps; i++) {
    await g.moveBy(by / steps.toDouble(), timeStamp: Duration(milliseconds: 16 * (i + 1)));
    await tester.pump(const Duration(milliseconds: 16));
  }
  if (lift) {
    await g.up();
  }
  return g;
}

void main() {
  late NvCanvasController c;

  setUp(() => c = NvCanvasController.open(
        runtimeLibrary: runtimeLibraryPath(),
        app: ffi.DynamicLibrary.open(appLibraryPath()),
      ));

  tearDown(() {
    if (!c.isDisposed) {
      c.dispose();
    }
  });

  Future<void> mount(WidgetTester tester) async {
    tester.view.physicalSize = surface;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: Align(
        alignment: Alignment.topLeft,
        child: SizedBox.fromSize(size: surface, child: NvCanvasView(controller: c)),
      ),
    ));
    await settle(tester, c);
  }

  String readout() => text(c, (s) => s.startsWith('scale '));

  testWidgets('lays out the four panels in one column at phone width', (tester) async {
    await mount(tester);
    final titles = ['Transform canvas', 'Swipe to dismiss in a scroll view', 'Long press, then drag to reorder',
        'Manual and custom recognizers'];
    final tops = [for (final t in titles) centerOf(c, t).dy];
    expect(tops, orderedEquals([...tops]..sort()), reason: 'panels stack vertically');
    for (final t in titles) {
      expect(c.withTree((tree) => _texts(tree).firstWhere((e) => e.$1 == t).$2.right), lessThanOrEqualTo(surface.width));
    }
    expect(readout(), 'scale 1.00× · angle 0° · offset 0, 0');
    expect(text(c, (s) => s.startsWith('6 of 6 cards')), isNotEmpty);
  });

  testWidgets('a drag pans the art, two fingers pinch it, a double tap resets it', (tester) async {
    await mount(tester);
    final art = centerOf(c, 'pinch · rotate · pan');
    await dragBy(tester, art, const Offset(60, 30), kind: PointerDeviceKind.mouse);
    await settle(tester, c);
    expect(readout(), 'scale 1.00× · angle 0° · offset 60, 30');

    final a = await tester.startGesture(art + const Offset(-40, 0), pointer: 2);
    final b = await tester.startGesture(art + const Offset(40, 0), pointer: 3);
    for (var i = 1; i <= 8; i++) {
      await a.moveBy(const Offset(-5, 0), timeStamp: Duration(milliseconds: 16 * i));
      await b.moveBy(const Offset(5, 0), timeStamp: Duration(milliseconds: 16 * i));
      await tester.pump(const Duration(milliseconds: 16));
    }
    await a.up();
    await b.up();
    await settle(tester, c);
    final scale = double.parse(RegExp(r'scale ([0-9.]+)').firstMatch(readout())!.group(1)!);
    // Each finger moved 40 dp outwards: the span doubled.
    expect(scale, closeTo(2.0, 0.05), reason: readout());

    for (var i = 0; i < 2; i++) {
      await tester.tapAt(art + const Offset(0, 50), pointer: 4 + i);
      await tester.pump(const Duration(milliseconds: 80));
    }
    await settle(tester, c);
    expect(readout(), 'scale 1.00× · angle 0° · offset 0, 0');
    expect(text(c, (s) => s.startsWith('taps ')), startsWith('taps 0 · double taps 1'));
  });

  testWidgets('a trackpad pinch scales the art', (tester) async {
    await mount(tester);
    final art = centerOf(c, 'pinch · rotate · pan');
    final pad = await tester.createGesture(kind: PointerDeviceKind.trackpad);
    await pad.panZoomStart(art);
    await pad.panZoomUpdate(art, scale: 1.2);
    await pad.panZoomUpdate(art, scale: 1.44);
    await pad.panZoomEnd();
    await settle(tester, c);
    // Two updates: the pinch begins on the first and activates on the second, then ends.
    expect(readout(), startsWith('scale 1.44×'));
  });

  testWidgets('a sideways drag dismisses a card, a vertical one does not', (tester) async {
    await mount(tester);
    await dragBy(tester, centerOf(c, 'Design review'), const Offset(-170, 2), steps: 20);
    await settle(tester, c, 10);
    expect(text(c, (s) => s.contains('cards ·')), '5 of 6 cards · last dismissed: Design review ← left');

    await dragBy(tester, centerOf(c, 'Package delivered'), const Offset(2, -60));
    await settle(tester, c, 10);
    expect(text(c, (s) => s.contains('cards ·')), startsWith('5 of 6 cards'));
  });

  testWidgets('holding a row lifts it and the same finger drags it into place', (tester) async {
    await mount(tester);
    final g = await tester.startGesture(centerOf(c, 'Inbox'), pointer: 1);
    await settle(tester, c, 1);
    // The press rests without a single move: the lift comes from the frame clock.
    await elapse(tester, c, const Duration(milliseconds: 450));
    expect(text(c, (s) => s.startsWith('lifted ')), 'lifted Inbox · moves 0');
    for (var i = 1; i <= 10; i++) {
      await g.moveBy(const Offset(0, 10.2), timeStamp: Duration(milliseconds: 420 + 16 * i));
      await tester.pump(const Duration(milliseconds: 16));
    }
    expect(text(c, (s) => s.startsWith('lifted ')), 'lifted Inbox · moves 0');
    await g.up();
    await settle(tester, c, 10);
    expect(text(c, (s) => s.startsWith('Today ·') || s.startsWith('Inbox ·')), 'Today · Upcoming · Inbox · Projects · Archive');
  });

  testWidgets('a single tap toggles the HUD once the double-tap window passed', (tester) async {
    await mount(tester);
    final art = centerOf(c, 'pinch · rotate · pan');
    String taps() => text(c, (s) => s.startsWith('taps '));
    await tester.tapAt(art);
    await settle(tester, c, 2);
    expect(taps(), 'taps 0 · double taps 0 · HUD shown', reason: 'still a possible double tap');
    await elapse(tester, c, const Duration(milliseconds: 450));
    expect(taps(), 'taps 1 · double taps 0 · HUD hidden');
  });

  testWidgets('an inward drag from the left edge is an edge swipe', (tester) async {
    await mount(tester);
    final y = centerOf(c, 'Manual and custom recognizers').dy;
    await dragBy(tester, Offset(4, y), const Offset(110, 2), steps: 10);
    await settle(tester, c);
    expect(text(c, (s) => s.startsWith('Left-edge swipe')), 'Left-edge swipe: recognized ×1');
  });

  testWidgets('the manual pad activates at its threshold and counts two-finger taps', (tester) async {
    await mount(tester);
    final pad = centerOf(c, 'Manual pad: drag 60 dp or touch with two fingers');
    String status() => text(c, (s) => s.contains(' of 60 dp'));
    await dragBy(tester, pad - const Offset(60, 0), const Offset(90, 0), steps: 10);
    await settle(tester, c);
    expect(status(), 'End · 0 contacts · 0% of 60 dp · activated ×1');

    final a = await tester.startGesture(pad - const Offset(30, 0), pointer: 7);
    final b = await tester.startGesture(pad + const Offset(30, 0), pointer: 8);
    await tester.pump(const Duration(milliseconds: 40));
    await a.up();
    await b.up();
    await settle(tester, c);
    expect(text(c, (s) => s.startsWith('Two-finger taps')), 'Two-finger taps ×1');
  });
}
