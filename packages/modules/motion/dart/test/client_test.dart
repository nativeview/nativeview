import 'dart:io';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_motion_dart/ffi.dart';
import 'package:test/test.dart';

String _dylibName(String stem) {
  if (Platform.isMacOS) return 'lib$stem.dylib';
  if (Platform.isWindows) return '$stem.dll';
  return 'lib$stem.so';
}

String? _findRepoRoot() {
  final env = Platform.environment['NV_REPO_ROOT'];
  if (env != null && env.isNotEmpty) return env;
  var dir = Directory.current;
  while (true) {
    if (File('${dir.path}/Cargo.lock').existsSync()) return dir.path;
    final parent = dir.parent;
    if (parent.path == dir.path) return null;
    dir = parent;
  }
}

void _exerciseClient(MotionClient client) {
  client.clear();
  final spring = client.springFromDurationBounce(0.5, 0.25);
  expect(spring.stiffness, greaterThan(0));

  client.animateSpring('x', spring, 0, 100, 0);
  expect(client.hasActive(), isTrue);
  final t1 = client.tick(0.1);
  expect(t1.active, isTrue);
  expect(t1.samples.first.value, greaterThan(0));

  final tEnd = client.tick(5.0);
  expect(tEnd.active, isFalse);
  expect(tEnd.completed, ['x']);
  expect(client.value('x'), closeTo(100, 1e-2));

  final eased = client.evalEasing(const EasingCurveCubicBezier(x1: 0.42, y1: 0, x2: 0.58, y2: 1), 0.5);
  expect(eased, closeTo(0.5, 1e-3));

  expect(client.computeStagger(5, 40, 0, const StaggerFromCenter()), [80, 40, 0, 40, 80]);

  final tl = client.evaluateTimeline(
    const [TimelineStepInput(track: 'alpha', startMs: 0, durationMs: 200, from: 0, to: 1, easing: EasingCurveLinear())],
    100,
  );
  expect(tl, hasLength(1));
  expect(tl.first.value, closeTo(0.5, 1e-3));

  const decay = DecaySpec(decelerationPerMs: 0.998, stopVelocityEps: 0.5, maxVelocity: 20000);
  expect(client.decayProjectedDistance(decay, 1000), greaterThan(400));

  const rb = RubberBandSpec(c: 0.55, minViewport: 200);
  final vis = client.evalRubberBand(rb, 100, 400);
  expect(vis, inExclusiveRange(0, 100));
  expect(client.evalRubberBandInverse(rb, vis, 400), closeTo(100, 1e-2));

  client.dragConfigure(
    DragConfig(
      axis: DragAxis.x,
      bounds: const DragBounds(minX: 0, maxX: 300, minY: 0, maxY: 0),
      elastic: rb,
      elasticViewport: 400,
      momentum: decay,
      spring: spring,
      snapPointsX: const [0, 150, 300],
      snapPointsY: const [],
    ),
    0,
    0,
  );
  client.dragBegin();
  final upd = client.dragUpdate(120, 0);
  expect(upd.dragging, isTrue);
  final rel = client.dragRelease(600, 0);
  expect(rel.dragging, isFalse);
  expect(rel.settling, isTrue);
  expect(rel.targetX, closeTo(300, 1e-3));
  client.clear();
}

void main() {
  final repoRoot = _findRepoRoot();
  final rtPath = Platform.environment['NV_RUNTIME_LIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nv_runtime')}' : null);
  final modPath = Platform.environment['NV_MOTION_DYLIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nativeview_motion')}' : null);
  final liveReady =
      rtPath != null && File(rtPath).existsSync() && modPath != null && File(modPath).existsSync();

  test(
    'MotionClient executes live Rust DirectMotionEngine via NvRuntimeRouterTransport and direct FFI',
    () {
      final api = RuntimeApi.open(rtPath!);
      final mod = MotionModule.load(modPath!);
      mod.reregister();
      final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);
      try {
        final routed = MotionClient.transport(session.routerTransport());
        _exerciseClient(routed);
        routed.dispose();

        final direct = MotionClient.resolve(mod.library);
        try {
          _exerciseClient(direct);
        } finally {
          direct.dispose();
        }
      } finally {
        session.dispose();
        mod.unregister();
      }
    },
    skip: liveReady ? false : 'Run `cargo xtask module build motion` to run live Dart test',
  );
}
