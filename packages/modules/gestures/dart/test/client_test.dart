import 'dart:io';

import 'package:nativeview_gestures_dart/ffi.dart';
import 'package:nativeview_host/ffi.dart';
import 'package:test/test.dart';

String _dylibName(String stem) {
  if (Platform.isMacOS) return 'lib$stem.dylib';
  if (Platform.isWindows) return '$stem.dll';
  return 'lib$stem.so';
}

String? _resolveLib(String envVar, String stem) {
  final env = Platform.environment[envVar];
  if (env != null && env.isNotEmpty && File(env).existsSync()) return env;
  final repoRoot = Platform.environment['NV_REPO_ROOT'];
  if (repoRoot != null && repoRoot.isNotEmpty) {
    final p = '$repoRoot/target/debug/${_dylibName(stem)}';
    if (File(p).existsSync()) return p;
  }
  var cur = Directory.current;
  for (var i = 0; i < 8; i++) {
    if (File('${cur.path}/Cargo.lock').existsSync()) {
      final p = '${cur.path}/target/debug/${_dylibName(stem)}';
      if (File(p).existsSync()) return p;
      break;
    }
    final parent = cur.parent;
    if (parent.path == cur.path) break;
    cur = parent;
  }
  return null;
}

const _defaultFilter = PointerFilter(
  pointerKindsMask: 7,
  buttonMask: 1,
  minPointers: 1,
  maxPointers: 10,
);

void _exerciseGestures(GesturesClient client) {
  final arena = client.createArena(800, 600);
  try {
    expect(client.liveArenaCount(), 1);
    expect(client.isIdle(arena), isTrue);
    expect(client.demand(arena, 0), isA<FrameDemandIdle>());

    final group = GestureSpecNodeGroup(
      composition: Composition.exclusive,
      children: const <GestureSpecNode>[
        GestureSpecNodeTap(
          config: TapConfig(count: 2, maxDurationMs: 0, maxDelayMs: 250, maxDistanceDp: 0, maxSpacingDp: 0, filter: _defaultFilter),
          handleId: 10,
          relations: <GestureRelation>[],
        ),
        GestureSpecNodeTap(
          config: TapConfig(count: 1, maxDurationMs: 0, maxDelayMs: 0, maxDistanceDp: 0, maxSpacingDp: 0, filter: _defaultFilter),
          handleId: 11,
          relations: <GestureRelation>[],
        ),
      ],
      handleId: 0,
      relations: const <GestureRelation>[],
    );
    final target = client.addTarget(arena, null, TreePriority.defaultValue, group);

    var sawDoubleTap = false;
    final seq = <(PointerPhase, int)>[
      (PointerPhase.down, 10000),
      (PointerPhase.up, 40000),
      (PointerPhase.down, 100000),
      (PointerPhase.up, 130000),
    ];
    for (final (phase, ts) in seq) {
      final step = client.onPointer(
        arena,
        PointerInput(
          pointerKind: PointerKind.touch,
          pointerId: 1,
          phase: phase,
          button: 0,
          buttons: phase == PointerPhase.down ? 1 : 0,
          x: 120,
          y: 120,
          primary: true,
          modifiersMask: 0,
          timestampUs: ts,
          hitTarget: target,
          scrollPending: false,
        ),
      );
      for (final ev in step.outcomes) {
        if (ev is GestureOutcomeTap && ev.target == target && ev.phase == GesturePhase.end && ev.tapCount == 2) {
          sawDoubleTap = true;
        }
      }
    }
    expect(sawDoubleTap, isTrue);

    final lpTarget = client.addTarget(
      arena,
      null,
      TreePriority.defaultValue,
      const GestureSpecNodeLongPress(
        config: LongPressConfig(minDurationMs: 400, maxDistanceDp: 10, filter: _defaultFilter),
        handleId: 20,
        relations: <GestureRelation>[],
      ),
    );
    final down = client.onPointer(
      arena,
      PointerInput(
        pointerKind: PointerKind.touch,
        pointerId: 2,
        phase: PointerPhase.down,
        button: 0,
        buttons: 1,
        x: 200,
        y: 200,
        primary: true,
        modifiersMask: 0,
        timestampUs: 1000000,
        hitTarget: lpTarget,
        scrollPending: false,
      ),
    );
    expect(down.nextDemand, isNot(isA<FrameDemandIdle>()));
    client.tick(arena, 1000);
    final fired = client.tick(arena, 1450);
    expect(
      fired.outcomes.any((ev) => ev is GestureOutcomeLongPress && ev.phase == GesturePhase.active),
      isTrue,
    );
  } finally {
    arena.close();
  }
  expect(client.liveArenaCount(), 0);
}

void main() {
  test('GesturesClient executes live Rust DirectGesturesEngine over libnv_runtime and direct FFI', () {
    final rtPath = _resolveLib('NV_RUNTIME_LIB', 'nv_runtime');
    final modPath = _resolveLib('NV_GESTURES_DYLIB', 'nativeview_gestures');
    if (rtPath == null || modPath == null) {
      markTestSkipped('Run `cargo xtask module build gestures` to run live Dart GesturesClient test.');
      return;
    }

    final api = RuntimeApi.open(rtPath);
    final mod = GesturesModule.load(modPath);
    mod.reregister();
    final session = RuntimeSession(api, width: 800, height: 600, scaleFactor: 2);
    final router = NvRuntimeRouterTransport(api, session.rawHandle);
    try {
      _exerciseGestures(GesturesClient.transport(router));
      _exerciseGestures(GesturesClient.resolve(mod.library));
    } finally {
      mod.unregister();
      session.dispose();
    }
  });
}
