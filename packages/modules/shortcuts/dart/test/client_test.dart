import 'dart:io';

import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_shortcuts_dart/ffi.dart';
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

ShortcutInput _input(
  String key, {
  String code = '',
  bool ctrl = false,
  bool meta = false,
  bool shift = false,
  bool alt = false,
  bool inTextInput = false,
  bool inInteractiveControl = false,
}) =>
    ShortcutInput(
      key: key,
      code: code,
      ctrl: ctrl,
      meta: meta,
      shift: shift,
      alt: alt,
      repeat: false,
      inTextInput: inTextInput,
      inInteractiveControl: inInteractiveControl,
      isComposing: false,
      keyCode: 0,
    );

void _exerciseClient(ShortcutsClient client) {
  client.clear();
  final globalScope = client.pushScope(0, true, false);
  expect(globalScope, greaterThan(0));

  const cmdK = ShortcutSpec(
    mods: 1,
    trigger: KeyTriggerPhysical(PhysicalKeyCode.keyK),
    inputPolicy: ShortcutInputPolicy.allowInTextInput,
    controlPolicy: ShortcutControlPolicy.blockOnInteractiveControl,
    preventDefault: true,
    allowRepeat: false,
  );
  final cmdKId = client.register(globalScope, cmdK);
  expect(client.formatHint(cmdK, PlatformKeyStyle.apple), '⌘K');
  expect(client.formatHint(cmdK, PlatformKeyStyle.standard), 'Ctrl+K');

  const helpQ = ShortcutSpec(
    mods: 0,
    trigger: KeyTriggerLogicalChar(0x3F), // '?'
    inputPolicy: ShortcutInputPolicy.blockInTextInput,
    controlPolicy: ShortcutControlPolicy.blockOnInteractiveControl,
    preventDefault: true,
    allowRepeat: false,
  );
  final helpId = client.register(globalScope, helpQ);

  expect(
    client.resolve(_input('л', code: 'KeyK', meta: true, inTextInput: true), PlatformKeyStyle.apple),
    cmdKId,
  );
  expect(
    client.resolve(_input('?', code: 'Slash', inTextInput: true), PlatformKeyStyle.standard),
    isNull,
  );
  expect(
    client.resolve(_input('?', code: 'Slash'), PlatformKeyStyle.standard),
    helpId,
  );

  // Modal barrier + Named trigger
  final modalScope = client.pushScope(10, true, true);
  const escSpec = ShortcutSpec(
    mods: 0,
    trigger: KeyTriggerNamed(NamedShortcutKey.escape),
    inputPolicy: ShortcutInputPolicy.allowInTextInput,
    controlPolicy: ShortcutControlPolicy.blockOnInteractiveControl,
    preventDefault: true,
    allowRepeat: false,
  );
  final escId = client.register(modalScope, escSpec);
  expect(client.resolve(_input('k', code: 'KeyK', meta: true), PlatformKeyStyle.apple), isNull);
  expect(client.resolve(_input('Escape', code: 'Escape'), PlatformKeyStyle.apple), escId);
  expect(client.setScopeActive(modalScope, false), isTrue);
  expect(client.resolve(_input('k', code: 'KeyK', meta: true), PlatformKeyStyle.apple), cmdKId);

  // Conflicts + portability + parsers
  final dupId = client.register(globalScope, cmdK);
  final conflicts = client.detectConflicts();
  expect(conflicts, hasLength(1));
  expect(conflicts.first.winnerBindingId, dupId);
  expect(conflicts.first.shadowedBindingId, cmdKId);

  client.validatePortable(cmdK);
  expect(
    () => client.validatePortable(
      const ShortcutSpec(
        mods: 16,
        trigger: KeyTriggerLogicalChar(0x61), // 'a'
        inputPolicy: ShortcutInputPolicy.blockInTextInput,
        controlPolicy: ShortcutControlPolicy.blockOnInteractiveControl,
        preventDefault: true,
        allowRepeat: false,
      ),
    ),
    throwsA(isA<DirectException>()),
  );
  expect(client.parsePhysicalCode('KeyK'), PhysicalKeyCode.keyK);
  expect(client.parseNamedKey('Esc'), NamedShortcutKey.escape);
  expect(client.detectPlatformFromBrowser('MacIntel', 'Mozilla/5.0'), PlatformKeyStyle.apple);
  expect(() => client.register(99999, cmdK), throwsA(isA<DirectException>()));
  client.clear();
}

void main() {
  final repoRoot = _findRepoRoot();
  final rtPath = Platform.environment['NV_RUNTIME_LIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nv_runtime')}' : null);
  final modPath = Platform.environment['NV_SHORTCUTS_DYLIB'] ??
      (repoRoot != null ? '$repoRoot/target/debug/${_dylibName('nativeview_shortcuts')}' : null);
  final liveReady =
      rtPath != null && File(rtPath).existsSync() && modPath != null && File(modPath).existsSync();

  test(
    'ShortcutsClient executes live Rust DirectShortcutsEngine via NvRuntimeRouterTransport and direct FFI',
    () {
      final api = RuntimeApi.open(rtPath!);
      final mod = ShortcutsModule.load(modPath!);
      mod.reregister();
      final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);
      try {
        final routed = ShortcutsClient.transport(session.routerTransport());
        _exerciseClient(routed);
        routed.dispose();

        final direct = ShortcutsClient.resolve(mod.library);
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
    skip: liveReady ? false : 'Run `cargo xtask module build shortcuts` to run live Dart test',
  );
}
