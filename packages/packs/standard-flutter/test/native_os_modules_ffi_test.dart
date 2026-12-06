// Live E2E test for `libnv_os_modules` C-ABI bundle loaded via `dart:ffi` into
// `NvDirectOsModules` and exercised by the real Rust `DirectOsProbeApp` (`libnativeview_host_fixture_app`)
// across `libnv_runtime` v8 (zero Dart `NativeCallable` hops for all 6 core OS modules:
// clipboard, filesystem, haptics, linking, secure-store, and system-env).
import 'dart:ffi' as ffi;
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_standard_flutter/nativeview_standard_flutter.dart';

String _lib(String env, String stem) {
  final fromEnv = Platform.environment[env];
  if (fromEnv != null && fromEnv.isNotEmpty) return fromEnv;
  final name = Platform.isWindows ? '$stem.dll' : Platform.isMacOS ? 'lib$stem.dylib' : 'lib$stem.so';
  final path = '${Directory.current.path}/../../../target/debug/$name';
  if (!File(path).existsSync()) {
    throw StateError('$name not found: set $env or run `cargo build -p nativeview-runtime-cdylib -p nativeview-host-fixtures`');
  }
  return path;
}

String _osModulesLibPath() {
  final fromEnv = Platform.environment['NV_OS_MODULES_LIB'];
  if (fromEnv != null && fromEnv.isNotEmpty) return fromEnv;
  final name = Platform.isWindows
      ? 'nv_os_modules.dll'
      : Platform.isMacOS
          ? 'libnv_os_modules.dylib'
          : 'libnv_os_modules.so';
  final candidates = <String>[
    '${Directory.current.path}/../../../cxx/os-modules/build/$name',
    '${Directory.current.path}/../../../target/os-modules/$name',
  ];
  for (final c in candidates) {
    if (File(c).existsSync()) return c;
  }
  throw StateError('$name not found: set NV_OS_MODULES_LIB or build cxx/os-modules');
}

List<RuntimeEvent> _probe(RuntimeSession session, Map<String, Object?> props) {
  session.setProps(props);
  session.tick(0);
  return session.drainEmittedEvents();
}

Map<Object?, Object?> _eventMap(List<RuntimeEvent> events, String name) {
  final found = events.lastWhere(
    (e) => e.name == name,
    orElse: () => throw StateError('expected event "$name" in ${events.map((e) => e.name).toList()}'),
  );
  return found.value! as Map<Object?, Object?>;
}

void main() {
  testWidgets(
      'libnv_os_modules dart:ffi registers all 6 native OS modules onto libnv_runtime',
      (tester) async {
    final osLibPath = _osModulesLibPath();
    final api = RuntimeApi.open(_lib('NV_RUNTIME_LIB', 'nv_runtime'));
    final fixtureLib = ffi.DynamicLibrary.open(_lib('NV_HOST_FIXTURE_APP_LIB', 'nativeview_host_fixture_app'));
    final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);
    final pbName = 'io.github.nativeview.flutter.native_os_modules.test.$pid';
    final modules = NvDirectOsModules(
      bindFlutterAdapters: false,
      osModulesLibraryPath: osLibPath,
      nativeClipboardPasteboardName: pbName,
    );
    expect(modules.usesNativeClipboard, isTrue);
    expect(modules.usesNativeFilesystem, isTrue);
    expect(modules.usesNativeHaptics, isTrue);
    expect(modules.usesNativeLinking, isTrue);
    expect(modules.usesNativeSecureStore, isTrue);
    expect(modules.usesNativeSystemEnv, isTrue);

    final secSvc = 'io.github.nativeview.flutter.native_sec.test.$pid';
    const secAcct = 'probe';
    addTearDown(() {
      session.dispose();
      modules.dispose();
    });

    expect(modules.registerOnSession(session), ModStatus.ok.code);
    session.attachAppLibrary(fixtureLib, symbol: 'nv_direct_os_probe_get_interface');
    session.tick(0);
    final initialEvents = session.drainEmittedEvents();

    // Retained `theme_changed` & `locale_changed` snapshots seeded by native `system_env` replay on attach.
    final seededTheme = _eventMap(initialEvents, 'direct_theme');
    expect(seededTheme['accent_rgba']! as int, isNot(0));
    expect(seededTheme['font_scale_x1000']! as int, inInclusiveRange(500, 3500));
    final seededLocale = _eventMap(initialEvents, 'direct_locale');
    expect((seededLocale['tag']! as String).isNotEmpty, isTrue);
    expect((seededLocale['timezone']! as String).isNotEmpty, isTrue);

    // 1. All 6 Direct*Client ops tables resolve in Rust (all 6 backed by native C++ `libnv_os_modules`).
    final presence = _eventMap(_probe(session, const {'cmd': 'ops_presence'}), 'ops_presence');
    expect(presence['bound'], isTrue);
    expect(presence['clipboard'], isTrue);
    expect(presence['filesystem'], isTrue);
    expect(presence['haptics'], isTrue);
    expect(presence['linking'], isTrue);
    expect(presence['secure_store'], isTrue);
    expect(presence['system_env'], isTrue);

    // 2. Native OS clipboard (>20 KiB UTF-8 sync + async round-trip on isolated named pasteboard).
    if (Platform.isMacOS || Platform.isWindows) {
      final largeText = 'NV-NATIVE-OS-MOD-CLIP-é🚀-' * 800;
      final clipSync = _eventMap(
        _probe(session, <String, Object?>{'cmd': 'clipboard_sync', 'text': largeText, 'write': true, 'clear': false}),
        'clipboard_sync',
      );
      expect(clipSync['write_status'], 0);
      expect(clipSync['has_text'], isTrue);
      expect(clipSync['text'], largeText);

      final asyncInitial = _probe(session, const {'cmd': 'clipboard_read_async'});
      session.tick(0);
      final clipAsync = _eventMap(
        <RuntimeEvent>[...asyncInitial, ...session.drainEmittedEvents()],
        'clipboard_async_done',
      );
      expect(clipAsync['status'], 0);
      expect(clipAsync['has_value'], isTrue);
      expect(clipAsync['text'], largeText);

      final clipCleared = _eventMap(
        _probe(session, const {'cmd': 'clipboard_sync', 'write': false, 'clear': true}),
        'clipboard_sync',
      );
      expect(clipCleared['clear_status'], 0);
      expect(clipCleared['after_clear_has_text'], isFalse);
    }

    // 2b. Native OS filesystem: all 6 standard paths + cancel-before-run picker safety (zero modal UI).
    for (final kind in const <StandardPathKind>[
      StandardPathKind.data,
      StandardPathKind.cache,
      StandardPathKind.config,
      StandardPathKind.temp,
      StandardPathKind.documents,
      StandardPathKind.downloads,
    ]) {
      final stdEv = _eventMap(
        _probe(session, <String, Object?>{'cmd': 'filesystem_std_path', 'kind': kind.rawValue}),
        'filesystem_std_path',
      );
      expect(stdEv['status'], 0, reason: 'native standard_path failed for $kind');
      final p = stdEv['path']! as String;
      expect(p.isNotEmpty, isTrue, reason: 'empty native standard_path for $kind');
      if (kind == StandardPathKind.temp) {
        expect(Directory(p).existsSync(), isTrue);
      }
    }
    final pickStart = _eventMap(
      _probe(session, const {'cmd': 'filesystem_pick_files', 'title': 'Native Cancel Probe'}),
      'async_started',
    );
    final pickReqId = pickStart['req_id']! as int;
    expect(pickReqId, greaterThan(0));
    final pickCancel = _eventMap(_probe(session, const {'cmd': 'cancel_last_async'}), 'cancel_result');
    expect(pickCancel['req_id'], pickReqId);

    // 3. Native OS haptics: all 9 variants succeed on macOS, honest Unsupported on Linux/Windows.
    final hapEv = _eventMap(_probe(session, const {'cmd': 'haptics_all'}), 'haptics_all');
    if (Platform.isMacOS) {
      expect(hapEv['status'], 0);
      expect(hapEv['count'], 9);
    } else {
      expect(hapEv['status'], ModStatus.unsupported.code);
    }

    // 4. Native OS linking: `can_open_url` + `on_url_opened` -> `url_received` + `take_pending_url`.
    if (Platform.isMacOS) {
      final linkHttps = _eventMap(
        _probe(session, const {'cmd': 'linking_probe', 'url': 'https://example.com', 'open': false}),
        'linking_probe',
      );
      expect(linkHttps['can_open_status'], 0);
      expect(linkHttps['can_open'], isTrue);

      final linkBogus = _eventMap(
        _probe(session, const {'cmd': 'linking_probe', 'url': 'nv-bogus-scheme-fl-xyz://open', 'open': false}),
        'linking_probe',
      );
      expect(linkBogus['can_open_status'], 0);
      expect(linkBogus['can_open'], isFalse);
    }
    expect(modules.onUrlOpened('not a url'), ModStatus.invalidArg.code);
    expect(modules.onUrlOpened('  nv://flutter/native-link?ok=1\n'), ModStatus.ok.code);
    session.tick(0);
    final urlEv = _eventMap(session.drainEmittedEvents(), 'direct_url');
    expect(urlEv['count'], 1);
    expect(urlEv['url'], 'nv://flutter/native-link?ok=1');

    // 5. Native OS system-env: live `get_theme` + `get_locale`.
    final sysEv = _eventMap(_probe(session, const {'cmd': 'system_env_probe'}), 'system_env_probe');
    expect(sysEv['theme_status'], 0);
    expect(sysEv['locale_status'], 0);
    expect(sysEv['accent_rgba']! as int, isNot(0));
    expect(sysEv['font_scale_x1000']! as int, inInclusiveRange(500, 3500));
    expect((sysEv['tag']! as String).isNotEmpty, isTrue);

    // 6. Native OS secure-store: real Keychain / CredMan round-trip (with cleanup).
    final secRes = _eventMap(
      _probe(session, <String, Object?>{
        'cmd': 'secure_store_probe',
        'service': secSvc,
        'account': secAcct,
        'secret': 'native-os-secret-0123',
        'repeat': 4,
        'delete': true,
      }),
      'secure_store_probe',
    );
    if (Platform.isMacOS) {
      final setSt = secRes['set_status']! as int;
      if (setSt == 0) {
        expect(secRes['get_status'], 0);
        expect(secRes['matches'], isTrue);
        expect(secRes['delete_status'], 0);
        expect(secRes['deleted'], isTrue);
        expect(secRes['after_present'], isFalse);
      } else {
        expect(setSt, anyOf(ModStatus.permissionDenied.code, ModStatus.ioError.code));
      }
    }

    // 7. Explicit custom Dart adapters override native ops selectively while others stay native.
    final customModules = NvDirectOsModules(
      bindFlutterAdapters: false,
      osModulesLibraryPath: osLibPath,
      clipboardAdapter: InMemoryClipboardAdapter(),
      standardPathResolver: (StandardPathKind kind) => '/custom/${kind.name}',
      linkingAdapter: const UnsupportedLinkingAdapter(),
    );
    addTearDown(customModules.dispose);
    expect(customModules.usesNativeClipboard, isFalse);
    expect(customModules.usesNativeFilesystem, isFalse);
    expect(customModules.usesNativeLinking, isFalse);
    expect(customModules.usesNativeHaptics, isTrue);
    expect(customModules.usesNativeSecureStore, isTrue);
    expect(customModules.usesNativeSystemEnv, isTrue);

    // 8. Clean detach -> dispose unregisters BEFORE destroying native ops tables (zero UAF/crash).
    session.detachApp();
    modules.dispose();
    expect(modules.isDisposed, isTrue);
    session.attachAppLibrary(fixtureLib, symbol: 'nv_direct_os_probe_get_interface');
    final afterDispose = _eventMap(_probe(session, const {'cmd': 'ops_presence'}), 'ops_presence');
    expect(afterDispose['clipboard'], isFalse);
    expect(afterDispose['filesystem'], isFalse);
    expect(afterDispose['haptics'], isFalse);
    expect(afterDispose['linking'], isFalse);
    expect(afterDispose['secure_store'], isFalse);
    expect(afterDispose['system_env'], isFalse);
  });
}
