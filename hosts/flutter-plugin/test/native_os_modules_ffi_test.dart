// Live E2E test for `libnve_os_modules` C-ABI bundle loaded via `dart:ffi` into
// `NveDirectOsModules` and exercised by the real Rust `DirectOsProbeApp` (`libnve_host_fixture_app`)
// across `libnve_runtime` v8 (zero Dart `NativeCallable` hops for clipboard, haptics, secure-store).
import 'dart:ffi' as ffi;
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:nve_flutter/nve_flutter.dart';

String _lib(String env, String stem) {
  final fromEnv = Platform.environment[env];
  if (fromEnv != null && fromEnv.isNotEmpty) return fromEnv;
  final name = Platform.isWindows ? '$stem.dll' : Platform.isMacOS ? 'lib$stem.dylib' : 'lib$stem.so';
  final path = '${Directory.current.path}/../../target/debug/$name';
  if (!File(path).existsSync()) {
    throw StateError('$name not found: set $env or run `cargo build -p nve-runtime -p nve-host-fixtures`');
  }
  return path;
}

String _osModulesLibPath() {
  final fromEnv = Platform.environment['NVE_OS_MODULES_LIB'];
  if (fromEnv != null && fromEnv.isNotEmpty) return fromEnv;
  final name = Platform.isWindows
      ? 'nve_os_modules.dll'
      : Platform.isMacOS
          ? 'libnve_os_modules.dylib'
          : 'libnve_os_modules.so';
  final candidates = <String>[
    '${Directory.current.path}/../../cxx/os-modules/build/$name',
    '${Directory.current.path}/../../target/os-modules/$name',
  ];
  for (final c in candidates) {
    if (File(c).existsSync()) return c;
  }
  throw StateError('$name not found: set NVE_OS_MODULES_LIB or build cxx/os-modules');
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
  testWidgets('libnve_os_modules dart:ffi registers native clipboard, haptics, and secure-store onto libnve_runtime',
      (tester) async {
    final osLibPath = _osModulesLibPath();
    final api = RuntimeApi.open(_lib('NVE_RUNTIME_LIB', 'nve_runtime'));
    final fixtureLib = ffi.DynamicLibrary.open(_lib('NVE_HOST_FIXTURE_APP_LIB', 'nve_host_fixture_app'));
    final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);
    final pbName = 'dev.nve.flutter.native_os_modules.test.$pid';
    final modules = NveDirectOsModules(
      bindFlutterAdapters: false,
      osModulesLibraryPath: osLibPath,
      nativeClipboardPasteboardName: pbName,
    );
    expect(modules.usesNativeClipboard, isTrue);
    expect(modules.usesNativeHaptics, isTrue);
    expect(modules.usesNativeSecureStore, isTrue);

    final secSvc = 'dev.nve.flutter.native_sec.test.$pid';
    const secAcct = 'probe';
    addTearDown(() {
      session.dispose();
      modules.dispose();
    });

    expect(modules.registerOnSession(session), ModStatus.ok.code);
    session.attachAppLibrary(fixtureLib, symbol: 'nve_direct_os_probe_get_interface');
    session.tick(0);
    session.drainEmittedEvents();

    // 1. All 6 Direct*Client ops tables resolve in Rust (clipboard/haptics/secure-store backed by C++).
    final presence = _eventMap(_probe(session, const {'cmd': 'ops_presence'}), 'ops_presence');
    expect(presence['bound'], isTrue);
    expect(presence['clipboard'], isTrue);
    expect(presence['haptics'], isTrue);
    expect(presence['secure_store'], isTrue);

    // 2. Native OS clipboard (>20 KiB UTF-8 sync + async round-trip on isolated named pasteboard).
    if (Platform.isMacOS || Platform.isWindows) {
      final largeText = 'NVE-NATIVE-OS-MOD-CLIP-é🚀-' * 800;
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

      // Clear isolated pasteboard cleanly.
      final clipCleared = _eventMap(
        _probe(session, const {'cmd': 'clipboard_sync', 'write': false, 'clear': true}),
        'clipboard_sync',
      );
      expect(clipCleared['clear_status'], 0);
      expect(clipCleared['after_clear_has_text'], isFalse);
    }

    // 3. Native OS haptics: all 9 variants succeed on macOS, honest Unsupported on Linux/Windows.
    final hapEv = _eventMap(_probe(session, const {'cmd': 'haptics_all'}), 'haptics_all');
    if (Platform.isMacOS) {
      expect(hapEv['status'], 0);
      expect(hapEv['count'], 9);
    } else {
      expect(hapEv['status'], ModStatus.unsupported.code);
    }

    // 4. Native OS secure-store: real Keychain / CredMan round-trip (with cleanup), or honest
    //    PermissionDenied/IoError on headless locked CI keychains.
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
        expect(
          setSt,
          anyOf(ModStatus.permissionDenied.code, ModStatus.ioError.code),
        );
      }
    }

    // 5. Explicit custom Dart adapter overrides native ops selectively while others stay native.
    final customModules = NveDirectOsModules(
      bindFlutterAdapters: false,
      osModulesLibraryPath: osLibPath,
      clipboardAdapter: InMemoryClipboardAdapter(),
    );
    addTearDown(customModules.dispose);
    expect(customModules.usesNativeClipboard, isFalse);
    expect(customModules.usesNativeHaptics, isTrue);
    expect(customModules.usesNativeSecureStore, isTrue);

    // 6. Clean detach -> dispose unregisters BEFORE destroying native ops tables (zero UAF/crash).
    session.detachApp();
    modules.dispose();
    expect(modules.isDisposed, isTrue);
    session.attachAppLibrary(fixtureLib, symbol: 'nve_direct_os_probe_get_interface');
    final afterDispose = _eventMap(_probe(session, const {'cmd': 'ops_presence'}), 'ops_presence');
    expect(afterDispose['clipboard'], isFalse);
    expect(afterDispose['haptics'], isFalse);
    expect(afterDispose['secure_store'], isFalse);
  });
}
