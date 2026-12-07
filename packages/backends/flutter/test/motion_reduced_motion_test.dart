// Live `libnv_runtime` + `libnv_motion` E2E test verifying:
// 1. Installing `DeclarativeMotionTickHook` from `libnv_motion` via the module-free
//    `RuntimeSession.installTickHookPlugin` C-ABI seam on a live `NvCanvasController`.
// 2. Forwarding `MediaQuery.disableAnimations` (`prefers-reduced-motion`) from `NvCanvasView`
//    into `NvCanvasController.setReducedMotion` on mount and live updates.
// 3. Clean `removeTickHook` lifecycle (second remove throws `NotFound`).
import 'dart:ffi' as ffi;
import 'dart:typed_data';

import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/live_runtime.dart';
import 'src/support.dart';

final class _ReducedMotionSpyController extends ChangeNotifier implements NvCanvasController {
  _ReducedMotionSpyController(this._scene);

  final SceneReader _scene;
  final List<bool> calls = <bool>[];
  final ValueNotifier<int> _focused = ValueNotifier<int>(0);
  final ValueNotifier<int> _close = ValueNotifier<int>(0);

  @override
  bool get isDisposed => false;
  @override
  ValueListenable<int> get focusedNode => _focused;
  @override
  ValueListenable<int> get closeRequestTarget => _close;
  @override
  int get focusedNodeId => 0;
  @override
  String? get defaultFontFamily => null;
  @override
  NvSceneResources get resources => InMemorySceneResources(const <int, (Key64, Uint8List)>{});
  @override
  T withTree<T>(T Function(NvSceneTree tree) read) => read(NvSceneTree(_scene));
  @override
  void setViewport(Size size, double devicePixelRatio) {}
  @override
  void setGestureSettings({required double touchSlop}) {}
  @override
  void setReducedMotion(bool reduced) => calls.add(reduced);
  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);

  @override
  void dispose() {
    _focused.dispose();
    _close.dispose();
    super.dispose();
  }
}

void main() {
  testWidgets('NvCanvasView forwards MediaQuery.disableAnimations into NvCanvasController.setReducedMotion',
      (tester) async {
    final b = SceneBuilder()..node(const Rect.fromLTWH(0, 0, 300, 200));
    final spy = _ReducedMotionSpyController(b.tree().s);
    addTearDown(spy.dispose);

    Widget wrap(bool disableAnimations) => MediaQuery(
          data: MediaQueryData(disableAnimations: disableAnimations),
          child: Directionality(
            textDirection: TextDirection.ltr,
            child: SizedBox(width: 300, height: 200, child: NvCanvasView(controller: spy)),
          ),
        );

    await tester.pumpWidget(wrap(false));
    expect(spy.calls, isNotEmpty);
    expect(spy.calls.last, isFalse);

    await tester.pumpWidget(wrap(true));
    expect(spy.calls.last, isTrue);

    await tester.pumpWidget(wrap(false));
    expect(spy.calls.last, isFalse);
  });

  testWidgets('live libnv_runtime + libnv_motion installs DeclarativeMotionTickHook and toggles reduced motion',
      (tester) async {
    final motionLib = ffi.DynamicLibrary.open(runtimeLib('NV_MOTION_LIB', 'nv_motion'));
    final c = openKitchenSink();
    addTearDown(() {
      if (!c.isDisposed) c.dispose();
    });

    final hookId = c.session.installTickHookPlugin(
      motionLib,
      symbol: 'nv_motion_install_declarative_hook',
    );
    expect(hookId, isPositive);

    Widget wrap(bool disableAnimations) => MediaQuery(
          data: MediaQueryData(disableAnimations: disableAnimations),
          child: liveHost(c),
        );

    await tester.pumpWidget(wrap(false));
    await settle(tester, c);
    expect(c.withTree((t) => t.s.nodeCapacity), greaterThan(1));

    // Toggle live reduced-motion on and off through MediaQuery -> NvCanvasView -> NvRuntimeApi.
    await tester.pumpWidget(wrap(true));
    await settle(tester, c);
    await tester.pumpWidget(wrap(false));
    await settle(tester, c);

    // Clean hook removal (second removal throws NotFound).
    c.session.removeTickHook(hookId);
    expect(
      () => c.session.removeTickHook(hookId),
      throwsA(isA<RuntimeException>().having((e) => e.status, 'status', NvRuntimeStatus.notFound)),
    );
  });
}
