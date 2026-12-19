import 'dart:io';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_tv_dart/ffi.dart';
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

SpatialFocusNode _node(int id, double x, double y, {int groupId = 0}) => SpatialFocusNode(
      id: id,
      rect: SpatialRect(x: x, y: y, width: 200, height: 120),
      groupId: groupId,
      disabled: false,
      trapsFocus: false,
      nextUp: 0,
      nextDown: 0,
      nextLeft: 0,
      nextRight: 0,
    );

void _exerciseClient(TvClient client) {
  client.clear();
  client.registerNodes([
    _node(1, 0, 0, groupId: 10),
    _node(2, 240, 0, groupId: 20),
    _node(3, 240, 160, groupId: 20),
  ]);
  expect(client.setFocus(1), isTrue);

  // EXT-5 FocusOutcome sealed variants
  expect(
    client.handleInput(const RemoteInput(action: RemoteAction.moveRight, timestampUs: 1000000, repeat: false)),
    const FocusOutcomeMoved(2),
  );
  expect(
    client.handleInput(const RemoteInput(action: RemoteAction.moveRight, timestampUs: 1005000, repeat: true)),
    const FocusOutcomeThrottled(),
  );
  expect(
    client.handleInput(const RemoteInput(action: RemoteAction.moveRight, timestampUs: 2000000, repeat: false)),
    const FocusOutcomeBlocked(),
  );
  expect(
    client.handleInput(const RemoteInput(action: RemoteAction.select, timestampUs: 2100000, repeat: false)),
    const FocusOutcomeAction(RemoteAction.select),
  );

  expect(client.moveFocus(FocusDirection.down), 3);
  expect(client.lastFocusedInGroup(20), 3);

  final insets = client.overscanForViewport(960, 540, 0.05);
  expect(insets.left, closeTo(48, 1e-3));
  final safe = client.overscanSafeRect(insets, 960, 540);
  expect(safe.width, closeTo(864, 1e-3));
  expect(safe.height, closeTo(486, 1e-3));

  expect(client.detectWebTvPlatform('Mozilla/5.0 (SMART-TV; Linux; Tizen 7.0)'), WebTvPlatform.tizen);
  expect(
    client.mapWebTvKey(
      WebTvPlatform.tizen,
      const WebKeyInput(
        key: 'Unidentified',
        code: '',
        keyCode: 10009,
        isComposing: false,
        commandModifier: false,
        textInput: TextInputContext.none,
      ),
    ),
    RemoteAction.back,
  );

  final gp = client.pollGamepad(const GamepadFrame(pressed: 1 << 15, axisX: 0, axisY: 0), 1000000);
  expect(gp, hasLength(1));
  expect(gp.first.action, RemoteAction.moveRight);
  client.clear();
}

void main() {
  final repoRoot = _findRepoRoot();
  final rtPath = Platform.environment['NV_RUNTIME_LIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nv_runtime')}' : null);
  final modPath = Platform.environment['NV_TV_DYLIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nativeview_tv')}' : null);
  final liveReady =
      rtPath != null && File(rtPath).existsSync() && modPath != null && File(modPath).existsSync();

  test(
    'TvClient executes live Rust DirectTvEngine via NvRuntimeRouterTransport and direct FFI',
    () {
      final api = RuntimeApi.open(rtPath!);
      final mod = TvModule.load(modPath!);
      mod.reregister();
      final session = RuntimeSession(api, width: 960, height: 540, scaleFactor: 2);
      try {
        final routed = TvClient.transport(session.routerTransport());
        _exerciseClient(routed);
        routed.dispose();

        final direct = TvClient.resolve(mod.library);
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
    skip: liveReady ? false : 'Run `cargo xtask module build tv` to run live Dart test',
  );
}
