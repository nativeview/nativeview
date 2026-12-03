// Live Direct-FFI OS modules & Flutter adapter integration suite:
// 1. Real Flutter `SystemChannels.platform` (`Clipboard.getData`/`setData`, `HapticFeedback.vibrate`),
//    `MethodChannel('dev.nve.filesystem')`, `MethodChannel('dev.nve.linking')`, and
//    `PlatformDispatcher` / `WidgetsBindingObserver` reactivity under `TestWidgetsFlutterBinding`.
// 2. Real end-to-end Rust `Direct*Client` (`nve_direct_os_probe_get_interface` in
//    `libnve_host_fixture_app`) <-> `libnve_runtime` v8 <-> Dart `NativeCallable` thunks,
//    >20 KiB clipboard & >18 KiB secure-store round-trips, async completion + explicit cancel,
//    late/duplicate completion suppression, retained `DirectEventHub` snapshot replay across
//    app hot-reload detach/re-attach, unregister, and post-`dispose()` safety.
import 'dart:async';
import 'dart:ffi' as ffi;
import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nve_standard_flutter/nve_standard_flutter.dart';

String _lib(String env, String stem) {
  final fromEnv = Platform.environment[env];
  if (fromEnv != null && fromEnv.isNotEmpty) {
    return fromEnv;
  }
  final name = Platform.isWindows ? '$stem.dll' : Platform.isMacOS ? 'lib$stem.dylib' : 'lib$stem.so';
  final path = '${Directory.current.path}/../../../target/debug/$name';
  if (!File(path).existsSync()) {
    throw StateError('$name not found: set $env or run `cargo build -p nve-runtime -p nve-host-fixtures`');
  }
  return path;
}

RuntimeApi _openRuntimeApi() => RuntimeApi.open(_lib('NVE_RUNTIME_LIB', 'nve_runtime'));

ffi.DynamicLibrary _openFixtureLib() =>
    ffi.DynamicLibrary.open(_lib('NVE_HOST_FIXTURE_APP_LIB', 'nve_host_fixture_app'));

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
  testWidgets('Full live libnve_runtime v8 FFI E2E: all 6 OS modules, async/cancel, events, hot-reload, dispose',
      (tester) async {
    final openedUrls = <String>[];
    String? mockClipboard = 'initial-platform-clip';
    final pickerGate = Completer<List<String>?>();
    var pickerMode = 'ok';
    final cancelledPickerIds = <int>[];

    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        switch (call.method) {
          case 'Clipboard.getData':
            return mockClipboard == null ? null : <String, Object?>{'text': mockClipboard};
          case 'Clipboard.setData':
            mockClipboard = (call.arguments as Map<Object?, Object?>)['text'] as String?;
            return null;
          case 'HapticFeedback.vibrate':
            return null;
          default:
            return null;
        }
      },
    );
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      MethodChannelFilePickerDelegate.defaultChannel,
      (call) async {
        if (call.method == 'cancel') {
          cancelledPickerIds.add((call.arguments as Map<Object?, Object?>)['requestId']! as int);
          return null;
        }
        if (call.method == 'pickFiles') {
          if (pickerMode == 'cancel') {
            return null;
          }
          if (pickerMode == 'slow') {
            return pickerGate.future;
          }
          return <String>['/flutter/picked_1.txt', '/flutter/picked_2.md'];
        }
        if (call.method == 'saveFile') {
          if (pickerMode == 'cancel') {
            return null;
          }
          return '/flutter/saved_out.txt';
        }
        return null;
      },
    );
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      FlutterLinkingAdapter.defaultChannel,
      (call) async {
        if (call.method == 'launchUrl') {
          return 'nve://cold-start/home';
        }
        if (call.method == 'openUrl') {
          openedUrls.add((call.arguments as Map<Object?, Object?>)['url']! as String);
          return true;
        }
        return null;
      },
    );
    addTearDown(() {
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, null);
      tester.binding.defaultBinaryMessenger
          .setMockMethodCallHandler(MethodChannelFilePickerDelegate.defaultChannel, null);
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(FlutterLinkingAdapter.defaultChannel, null);
    });

    // Seed initial Flutter PlatformDispatcher traits.
    tester.platformDispatcher
      ..platformBrightnessTestValue = ui.Brightness.light
      ..textScaleFactorTestValue = 1.25
      ..localeTestValue = const ui.Locale('en', 'US')
      ..accessibilityFeaturesTestValue = const FakeAccessibilityFeatures();
    addTearDown(() {
      tester.platformDispatcher
        ..clearPlatformBrightnessTestValue()
        ..clearTextScaleFactorTestValue()
        ..clearLocaleTestValue()
        ..clearAccessibilityFeaturesTestValue();
    });

    final api = _openRuntimeApi();
    final fixtureLib = _openFixtureLib();
    final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);
    final modules = NveDirectOsModules(
      accentRgba: accentColorToRgba(const ui.Color(0xFF1A73E8)),
      linkingAdapter: FlutterLinkingAdapter(
        enableChannelLauncher: true,
        queryLaunchUrlChannel: true,
      ),
    );
    addTearDown(() {
      session.dispose();
      modules.dispose();
    });

    // 1. Register all 6 leaves BEFORE attaching app so retained snapshots seed DirectEventHub.
    expect(modules.registerOnSession(session), ModStatus.ok.code);
    expect(modules.isRegistered, isTrue);
    await modules.flushPendingAdapters(); // queues the cold-start launchUrl from the mock channel

    // Attach real Rust DirectOsProbeApp.
    session.attachAppLibrary(fixtureLib, symbol: 'nve_direct_os_probe_get_interface');
    session.tick(0);
    final initialEvents = session.drainEmittedEvents();
    final seededTheme = _eventMap(initialEvents, 'direct_theme');
    final seededLocale = _eventMap(initialEvents, 'direct_locale');
    expect(seededTheme['color_scheme'], RawColorScheme.light.rawValue);
    expect(seededTheme['font_scale_x1000'], 1250);
    expect(seededTheme['accent_rgba'], 0x1A73E8FF);
    expect(seededLocale['tag'], 'en-US');
    expect(seededLocale['language'], 'en');
    expect(seededLocale['region'], 'US');

    // 2. Verify all 6 Direct*Client ops tables resolve in Rust.
    final presence = _eventMap(_probe(session, const {'cmd': 'ops_presence'}), 'ops_presence');
    expect(presence, <Object?, Object?>{
      'bound': true,
      'clipboard': true,
      'filesystem': true,
      'haptics': true,
      'linking': true,
      'secure_store': true,
      'system_env': true,
    });

    // 3. Clipboard: >20 KiB UTF-8 sync round-trip + async Clipboard.getData completion + clear.
    final largeText = 'NVE-FLUTTER-DIRECT-CLIP-é🚀-' * 800;
    expect(largeText.length, greaterThan(20000));
    final clipSync = _eventMap(
      _probe(session, <String, Object?>{'cmd': 'clipboard_sync', 'text': largeText, 'write': true, 'clear': false}),
      'clipboard_sync',
    );
    expect(clipSync['write_status'], 0);
    expect(clipSync['has_text'], isTrue);
    expect(clipSync['text'], largeText);
    await modules.flushPendingAdapters();
    expect(mockClipboard, largeText);

    // Async read from Rust -> Dart NativeCallable -> Flutter Clipboard.getData -> direct_async_done -> Rust!
    mockClipboard = 'async-clipboard-from-flutter-os';
    final asyncStartEvents = _probe(session, const {'cmd': 'clipboard_read_async'});
    expect(_eventMap(asyncStartEvents, 'async_started')['req_id'], greaterThan(0));
    await tester.pump();
    session.tick(0);
    final clipAsyncDone = _eventMap(session.drainEmittedEvents(), 'clipboard_async_done');
    expect(clipAsyncDone['status'], 0);
    expect(clipAsyncDone['has_value'], isTrue);
    expect(clipAsyncDone['text'], 'async-clipboard-from-flutter-os');

    // 4. Filesystem: real dart:io standard path + MethodChannel pickFiles/saveFile + cancel!
    final stdTemp = _eventMap(
      _probe(session, <String, Object?>{'cmd': 'filesystem_std_path', 'kind': StandardPathKind.temp.rawValue}),
      'filesystem_std_path',
    );
    expect(stdTemp['status'], 0);
    expect(Directory(stdTemp['path']! as String).existsSync(), isTrue);

    // pickFiles success
    _probe(session, const {'cmd': 'filesystem_pick_files', 'title': 'Choose Files', 'allow_multiple': true});
    await tester.pump();
    session.tick(0);
    final pickOk = _eventMap(session.drainEmittedEvents(), 'filesystem_pick_done');
    expect(pickOk['status'], 0);
    expect(pickOk['paths'], ['/flutter/picked_1.txt', '/flutter/picked_2.md']);

    // pickFiles user dismissal -> Ok(vec![]) (status 0, empty paths) per filesystem.nve.rs
    pickerMode = 'cancel';
    _probe(session, const {'cmd': 'filesystem_pick_files', 'title': 'Cancelled Dialog'});
    await tester.pump();
    session.tick(0);
    final pickDismissed = _eventMap(session.drainEmittedEvents(), 'filesystem_pick_done');
    expect(pickDismissed['status'], 0);
    expect(pickDismissed['paths'], isEmpty);

    // saveFile user dismissal -> Ok(None) (status 0, has_path: false) per filesystem.nve.rs
    _probe(session, const {'cmd': 'filesystem_save_file', 'title': 'Cancelled Save', 'default_name': 'demo.txt'});
    await tester.pump();
    session.tick(0);
    final saveDismissed = _eventMap(session.drainEmittedEvents(), 'filesystem_save_done');
    expect(saveDismissed['status'], 0);
    expect(saveDismissed['has_path'], isFalse);

    // saveFile success
    pickerMode = 'ok';
    _probe(session, const {'cmd': 'filesystem_save_file', 'title': 'Save As', 'default_name': 'demo.txt'});
    await tester.pump();
    session.tick(0);
    final saveOk = _eventMap(session.drainEmittedEvents(), 'filesystem_save_done');
    expect(saveOk['status'], 0);
    expect(saveOk['has_path'], isTrue);
    expect(saveOk['path'], '/flutter/saved_out.txt');

    // Slow pickFiles + explicit Rust cancel -> Dart NativeCallable.listener cancel(requestId), late completion ignored!
    pickerMode = 'slow';
    final slowStart = _eventMap(
      _probe(session, const {'cmd': 'filesystem_pick_files', 'title': 'Slow Picker'}),
      'async_started',
    );
    final slowReqId = slowStart['req_id']! as int;
    expect(slowReqId, greaterThan(0));
    final cancelEv = _eventMap(_probe(session, const {'cmd': 'cancel_last_async'}), 'cancel_result');
    expect(cancelEv['req_id'], slowReqId);
    // Allow NativeCallable.listener cancel dispatch to reach Dart isolate.
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 20)));
    await modules.flushPendingAdapters();
    expect(cancelledPickerIds, contains(slowReqId));
    // Completing the underlying picker late MUST NOT deliver a completion to Rust.
    pickerGate.complete(const <String>['/should/be/dropped.txt']);
    await tester.pump();
    session.tick(0);
    expect(session.drainEmittedEvents().where((e) => e.name == 'filesystem_pick_done'), isEmpty);

    // 5. Haptics: all 9 variants succeed end-to-end across Direct-FFI.
    final hapEv = _eventMap(_probe(session, const {'cmd': 'haptics_all'}), 'haptics_all');
    expect(hapEv['status'], 0);
    expect(hapEv['count'], 9);

    // 6. Linking: queued launch URL (take_pending_url), canOpenUrl, openUrl, dangerous scheme
    //    rejection, and a payload-free url_received wake-up the probe drains.
    final lnkValid = _eventMap(
      _probe(session, const {'cmd': 'linking_probe', 'url': 'https://nve.dev/flutter', 'open': true}),
      'linking_probe',
    );
    expect(lnkValid['has_pending'], isTrue);
    expect(lnkValid['pending_url'], 'nve://cold-start/home');
    expect(lnkValid['can_open'], isTrue);
    expect(lnkValid['open_status'], 0);
    await modules.flushPendingAdapters();
    expect(openedUrls, ['https://nve.dev/flutter']);

    final lnkDanger = _eventMap(
      _probe(session, const {'cmd': 'linking_probe', 'url': 'javascript:alert(1)', 'open': true}),
      'linking_probe',
    );
    expect(lnkDanger['can_open'], isFalse);
    expect(lnkDanger['open_status'], ModStatus.invalidArg.code);

    // Push incoming deep-link URL via NveDirectOsModules.onUrlOpened -> DirectEventHub -> Rust!
    expect(modules.onUrlOpened('nve://item/42?src=push'), ModStatus.ok.code);
    session.tick(0);
    final pushUrl = _eventMap(session.drainEmittedEvents(), 'direct_url');
    expect(pushUrl['url'], 'nve://item/42?src=push');
    expect(pushUrl['count'], 1);

    // 7. SecureStore: default backend MUST return Unsupported (zero plaintext fallback),
    //    then opt-in backend round-trips >18 KiB binary secret + delete cleanly.
    final secUnsupported = _eventMap(
      _probe(session, const {'cmd': 'secure_store_probe', 'service': 'nve.app', 'account': 'tok', 'secret': 'pw'}),
      'secure_store_probe',
    );
    expect(secUnsupported['set_status'], ModStatus.unsupported.code);
    expect(secUnsupported['get_status'], ModStatus.unsupported.code);
    expect(secUnsupported['delete_status'], ModStatus.unsupported.code);

    modules.secureStore.backend = InMemorySecureStoreBackend();
    final secOk = _eventMap(
      _probe(session, const {
        'cmd': 'secure_store_probe',
        'service': 'nve.app',
        'account': 'large-secret',
        'secret': '0123456789ABCDEF',
        'repeat': 1200, // 1200 * 17 = 20,400 bytes (> 18 KiB)
        'delete': true,
      }),
      'secure_store_probe',
    );
    expect(secOk['set_status'], 0);
    expect(secOk['get_status'], 0);
    expect(secOk['value_len'], 20400);
    expect(secOk['matches'], isTrue);
    expect(secOk['delete_status'], 0);
    expect(secOk['deleted'], isTrue);
    expect(secOk['after_present'], isFalse);

    // 8. SystemEnv: live PlatformDispatcher mutations trigger WidgetsBindingObserver -> DirectEventHub -> Rust!
    tester.platformDispatcher.platformBrightnessTestValue = ui.Brightness.dark;
    tester.platformDispatcher.accessibilityFeaturesTestValue = const FakeAccessibilityFeatures(
      highContrast: true,
      disableAnimations: true,
    );
    tester.platformDispatcher.textScaleFactorTestValue = 1.5;
    tester.platformDispatcher.localeTestValue = const ui.Locale('ar', 'EG');
    await tester.pump();
    session.tick(0);
    final liveEnvEvents = session.drainEmittedEvents();
    final liveTheme = _eventMap(liveEnvEvents, 'direct_theme');
    final liveLocale = _eventMap(liveEnvEvents, 'direct_locale');
    expect(liveTheme['color_scheme'], RawColorScheme.dark.rawValue);
    expect(liveTheme['contrast'], RawContrastLevel.high.rawValue);
    expect(liveTheme['reduced_motion'], isTrue);
    expect(liveTheme['font_scale_x1000'], 1500);
    expect(liveLocale['tag'], 'ar-EG');
    expect(liveLocale['language'], 'ar');
    expect(liveLocale['region'], 'EG');
    expect(liveLocale['text_direction'], NveSystemTextDirection.rtl.rawValue);

    // Direct pull via DirectSystemEnvClient agrees with live PlatformDispatcher state.
    final pullEnv = _eventMap(_probe(session, const {'cmd': 'system_env_probe'}), 'system_env_probe');
    expect(pullEnv['theme_status'], 0);
    expect(pullEnv['color_scheme'], RawColorScheme.dark.rawValue);
    expect(pullEnv['contrast'], RawContrastLevel.high.rawValue);
    expect(pullEnv['reduced_motion'], isTrue);
    expect(pullEnv['font_scale_x1000'], 1500);
    expect(pullEnv['locale_status'], 0);
    expect(pullEnv['tag'], 'ar-EG');
    expect(pullEnv['text_direction'], NveSystemTextDirection.rtl.rawValue);

    // 9. Hot-reload simulation: detach and re-attach app -> DirectEventHub replays latest retained snapshots!
    session.detachApp();
    session.attachAppLibrary(fixtureLib, symbol: 'nve_direct_os_probe_get_interface');
    session.tick(0);
    final replayedEvents = session.drainEmittedEvents();
    final replayedTheme = _eventMap(replayedEvents, 'direct_theme');
    final replayedLocale = _eventMap(replayedEvents, 'direct_locale');
    expect(replayedTheme['color_scheme'], RawColorScheme.dark.rawValue);
    expect(replayedTheme['font_scale_x1000'], 1500);
    expect(replayedLocale['tag'], 'ar-EG');

    // 10. Detach app (releasing surface HostOpsKeepAlive leases), then dispose modules, then re-attach:
    //     all 6 Direct*Client ops disappear cleanly and post-dispose calls are safe no-ops!
    session.detachApp();
    modules.dispose();
    expect(modules.isDisposed, isTrue);
    expect(modules.isRegistered, isFalse);

    session.attachAppLibrary(fixtureLib, symbol: 'nve_direct_os_probe_get_interface');
    final afterDisposePresence = _eventMap(_probe(session, const {'cmd': 'ops_presence'}), 'ops_presence');
    expect(afterDisposePresence, <Object?, Object?>{
      'bound': true,
      'clipboard': false,
      'filesystem': false,
      'haptics': false,
      'linking': false,
      'secure_store': false,
      'system_env': false,
    });

    // Mutating PlatformDispatcher or calling onUrlOpened after dispose must be harmless no-ops.
    tester.platformDispatcher.platformBrightnessTestValue = ui.Brightness.light;
    await tester.pump();
    expect(modules.onUrlOpened('nve://after-dispose'), ModStatus.ok.code);
    session.tick(0);
    expect(session.drainEmittedEvents(), isEmpty);
    expect(() => modules.registerOnSession(session), throwsStateError);
  });

  testWidgets('post-dispose late async completion, incoming linking channel, and controller re-registration',
      (tester) async {
    final slowClipboardGate = Completer<String?>();
    final slowClipboard = InMemoryClipboardAdapter(asyncReadHook: (_) => slowClipboardGate.future);

    final controller = NveCanvasController.open(
      runtimeLibrary: _lib('NVE_RUNTIME_LIB', 'nve_runtime'),
      app: _openFixtureLib(),
      appSymbol: 'nve_direct_os_probe_get_interface',
    );
    final modules = NveDirectOsModules(clipboardAdapter: slowClipboard);
    addTearDown(() {
      controller.dispose();
      modules.dispose();
    });

    // Register via NveCanvasController.
    expect(modules.registerOnController(controller), ModStatus.ok.code);
    expect(modules.isRegistered, isTrue);

    // Default NveDirectOsModules() linking MUST return honest false / Unsupported (zero fake Ok).
    final defaultLnk = _eventMap(
      _probe(controller.session, const {'cmd': 'linking_probe', 'url': 'https://nve.dev/default', 'open': true}),
      'linking_probe',
    );
    expect(defaultLnk['can_open'], isFalse);
    expect(defaultLnk['open_status'], ModStatus.unsupported.code);

    // Calling unregisterAll() or dispose() while a bound controller still has an attached app
    // MUST fail fast with StateError (no UI-isolate deadlock) and keep state intact.
    expect(modules.unregisterAll, throwsStateError);
    expect(modules.isRegistered, isTrue);
    expect(modules.dispose, throwsStateError);
    expect(modules.isDisposed, isFalse);
    expect(modules.isRegistered, isTrue);

    // Detach app first -> unregisterAll and re-registration succeed cleanly, then re-attach app.
    controller.session.detachApp();
    modules.unregisterAll();
    expect(modules.isRegistered, isFalse);
    expect(modules.registerOnController(controller), ModStatus.ok.code);
    expect(modules.isRegistered, isTrue);
    controller.session.attachAppLibrary(_openFixtureLib(), symbol: 'nve_direct_os_probe_get_interface');
    controller.session.tick(0);

    // Incoming deep link delivered over MethodChannel('dev.nve.linking') -> DirectEventHub -> Rust!
    final codec = const StandardMethodCodec();
    final encodedCall = codec.encodeMethodCall(
      const MethodCall('onUrlOpened', <String, Object?>{'url': 'nve://channel/deep-link'}),
    );
    await tester.runAsync(
      () => tester.binding.defaultBinaryMessenger.handlePlatformMessage(
        FlutterLinkingAdapter.defaultChannel.name,
        encodedCall,
        (_) {},
      ),
    );
    controller.session.tick(0);
    final channelUrl = _eventMap(controller.session.drainEmittedEvents(), 'direct_url');
    expect(channelUrl['url'], 'nve://channel/deep-link');

    // Start slow async clipboard read across live libnve_runtime, detach app mid-flight (which
    // invalidates the surface's async slot + releases surface leases), then dispose modules!
    final started = _probe(controller.session, const {'cmd': 'clipboard_read_async'});
    expect(_eventMap(started, 'async_started')['req_id'], greaterThan(0));
    expect(modules.clipboard.pendingRequestCount, 1);

    controller.session.detachApp();
    // Allow NativeCallable.listener cancel dispatch from invalidate_surface to run, then dispose.
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 20)));
    modules.dispose();
    expect(modules.clipboard.pendingRequestCount, 0);

    // Completing the slow future after detach + dispose must be silently suppressed (zero UAF/crash).
    slowClipboardGate.complete('stale-post-dispose-payload');
    await tester.pump();
    controller.session.tick(0);
    expect(controller.session.drainEmittedEvents().where((e) => e.name == 'clipboard_async_done'), isEmpty);

    // Pure-Dart headless mode (bindFlutterAdapters: false) reports honest Unsupported where unbound.
    final headless = NveDirectOsModules(bindFlutterAdapters: false);
    addTearDown(headless.dispose);
    expect(
      () => headless.clipboard.readText(nveSurfaceToken()),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      () => headless.haptics.selection(nveSurfaceToken()),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(
      () => headless.secureStore.getValue(nveSurfaceToken(), 'svc', 'acct'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.unsupported.code)),
    );
    expect(Directory(headless.filesystem.standardPath(nveSurfaceToken(), StandardPathKind.temp)).existsSync(), isTrue);

    // Explicit openUrlHandler / canOpenUrlHandler on FlutterLinkingAdapter works without MethodChannel.
    final customOpened = <Uri>[];
    final customLinking = FlutterLinkingAdapter(
      openUrlHandler: customOpened.add,
      canOpenUrlHandler: (uri) => uri.scheme == 'https',
    );
    expect(customLinking.canOpenUrl(Uri.parse('https://nve.dev')), isTrue);
    expect(customLinking.canOpenUrl(Uri.parse('mailto:a@b.c')), isFalse);
    customLinking.openUrl(Uri.parse('https://nve.dev/custom'));
    expect(customOpened, [Uri.parse('https://nve.dev/custom')]);
  });
}
