/// Thin Flutter host lifecycle binder registering all 6 Direct-FFI OS module leaves
/// (`packages/modules/{clipboard,filesystem,haptics,linking,secure-store,system-env}/dart`)
/// onto `NveRuntimeApi` v8 (`register_host_ops`, `unregister_host_ops`, `direct_async_done`,
/// `direct_event_emit`).
library;

import 'dart:isolate' show Isolate;

import 'package:nve_clipboard_dart/nve_clipboard_dart.dart';
import 'package:nve_filesystem_dart/nve_filesystem_dart.dart';
import 'package:nve_haptics_dart/nve_haptics_dart.dart';
import 'package:nve_host/nve_host.dart';
import 'package:nve_host/nve_host_ffi.dart';
import 'package:nve_linking_dart/nve_linking_dart.dart';
import 'package:nve_secure_store_dart/nve_secure_store_dart.dart';
import 'package:nve_system_env_dart/nve_system_env_dart.dart' as sys_env;

import 'adapters/clipboard_adapter.dart';
import 'adapters/common.dart';
import 'adapters/filesystem_adapter.dart';
import 'adapters/haptics_adapter.dart';
import 'adapters/linking_adapter.dart';
import 'adapters/system_env_adapter.dart';
import 'nve_canvas_controller.dart';

/// Lifecycle container wiring all 6 Dart Direct-FFI OS module leaves into `libnve_runtime` v8.
///
/// Mirrors SwiftUI's `NveDirectOsModules` and Compose's `NveAndroidDirectHosts`:
/// - All capability logic lives in `packages/modules/<cap>/dart/`.
/// - Register once per process/isolate onto [RuntimeApi], [RuntimeSession], or [NveCanvasController].
/// - Call [dispose] (or [unregisterAll]) on the owning isolate **strictly after** detaching or
///   disposing every [RuntimeSession] / [NveCanvasController] that uses these ops (attached apps
///   hold `DirectHostRegistry` keep-alive leases until `detachApp()` / `session.dispose()`, and
///   `unregister_host_ops` waits until all active leases drop). Sessions registered via
///   [registerOnSession] / [registerOnController] / [trackSession] are checked mechanically before
///   teardown so an out-of-order teardown fails fast with [StateError] instead of deadlocking the
///   Flutter UI isolate.
final class NveDirectOsModules {
  NveDirectOsModules._({
    required this.clipboard,
    required this.filesystem,
    required this.haptics,
    required this.linking,
    required this.secureStore,
    required this.systemEnv,
    this.flutterClipboard,
    this.methodChannelFilePicker,
    this.flutterHaptics,
    this.flutterLinking,
    this.flutterSystemEnv,
  });

  /// Constructs all 6 Direct-FFI OS module leaves with real Flutter adapters by default.
  ///
  /// - [secureStoreBackend] defaults to [UnsupportedSecureStoreBackend] (zero silent plaintext
  ///   disk fallback; inject a real OS keychain/keystore delegate or opt-in test backend).
  /// - [enableLinkingChannelLauncher] defaults to `false`: inbound route/deep-link observation is
  ///   active immediately, while external `linking.open_url` / `can_open_url` return honest
  ///   `Unsupported` / `false` until a platform handler is explicitly bound.
  /// - Pass [bindFlutterAdapters] `false` to construct pure-Dart leaves without Flutter SDK
  ///   channel/observer wiring (custom adapters may still be passed explicitly).
  factory NveDirectOsModules({
    bool bindFlutterAdapters = true,
    ClipboardPlatformAdapter? clipboardAdapter,
    StandardPathResolver? standardPathResolver,
    FilePickerDelegate? filePickerDelegate,
    bool attachMethodChannelFilePicker = true,
    HapticsPlatformAdapter? hapticsAdapter,
    LinkingPlatformAdapter? linkingAdapter,
    bool enableLinkingChannelLauncher = false,
    String? launchUrl,
    SecureStoreBackend? secureStoreBackend,
    sys_env.SystemEnvSnapshotProvider? systemEnvProvider,
    int accentRgba = sys_env.defaultSystemAccentRgba,
    DirectAdapterAsyncErrorHandler? onAdapterAsyncError,
  }) {
    final defaultClipboard = bindFlutterAdapters && clipboardAdapter == null
        ? FlutterClipboardAdapter(onAsyncError: onAdapterAsyncError)
        : null;
    final defaultPicker = bindFlutterAdapters && filePickerDelegate == null && attachMethodChannelFilePicker
        ? MethodChannelFilePickerDelegate(onAsyncError: onAdapterAsyncError)
        : null;
    final defaultHaptics = bindFlutterAdapters && hapticsAdapter == null
        ? FlutterHapticsAdapter(onAsyncError: onAdapterAsyncError)
        : null;
    final defaultLinking = bindFlutterAdapters && linkingAdapter == null
        ? FlutterLinkingAdapter(
            enableChannelLauncher: enableLinkingChannelLauncher,
            onAsyncError: onAdapterAsyncError,
          )
        : null;
    final defaultSystemEnv = bindFlutterAdapters && systemEnvProvider == null
        ? FlutterSystemEnvObserver(accentRgba: accentRgba)
        : null;

    final linking = DartLinkingHost(adapter: linkingAdapter ?? defaultLinking);
    if (launchUrl != null) linking.deliverLaunchUrl(launchUrl);
    return NveDirectOsModules._(
      clipboard: DartClipboardHost(adapter: clipboardAdapter ?? defaultClipboard),
      filesystem: DartFilesystemHost(
        standardPathResolver: standardPathResolver,
        pickerDelegate: filePickerDelegate ?? defaultPicker,
      ),
      haptics: DartHapticsHost(adapter: hapticsAdapter ?? defaultHaptics),
      linking: linking,
      secureStore: DartSecureStoreHost(backend: secureStoreBackend),
      systemEnv: sys_env.DartSystemEnvHost(provider: systemEnvProvider ?? defaultSystemEnv),
      flutterClipboard: defaultClipboard ?? (clipboardAdapter is FlutterClipboardAdapter ? clipboardAdapter : null),
      methodChannelFilePicker:
          defaultPicker ?? (filePickerDelegate is MethodChannelFilePickerDelegate ? filePickerDelegate : null),
      flutterHaptics: defaultHaptics ?? (hapticsAdapter is FlutterHapticsAdapter ? hapticsAdapter : null),
      flutterLinking: defaultLinking ?? (linkingAdapter is FlutterLinkingAdapter ? linkingAdapter : null),
      flutterSystemEnv: defaultSystemEnv ?? (systemEnvProvider is FlutterSystemEnvObserver ? systemEnvProvider : null),
    );
  }

  final Isolate _ownerIsolate = Isolate.current;

  final DartClipboardHost clipboard;
  final DartFilesystemHost filesystem;
  final DartHapticsHost haptics;
  final DartLinkingHost linking;
  final DartSecureStoreHost secureStore;
  final sys_env.DartSystemEnvHost systemEnv;

  final FlutterClipboardAdapter? flutterClipboard;
  final MethodChannelFilePickerDelegate? methodChannelFilePicker;
  final FlutterHapticsAdapter? flutterHaptics;
  final FlutterLinkingAdapter? flutterLinking;
  final FlutterSystemEnvObserver? flutterSystemEnv;

  final Set<RuntimeSession> _boundSessions = <RuntimeSession>{};

  ClipboardHostRegistration? _clipboardReg;
  FilesystemHostRegistration? _filesystemReg;
  SecureStoreHostRegistration? _secureStoreReg;
  LinkingHostRegistration? _linkingReg;
  sys_env.SystemEnvHostRegistration? _systemEnvReg;
  HapticsHostRegistration? _hapticsReg;

  bool _registered = false;
  bool _disposed = false;

  /// Whether all 6 OS module ops tables are currently registered in `libnve_runtime`.
  bool get isRegistered => _registered && !_disposed;

  /// Whether [dispose] has permanently torn down this container.
  bool get isDisposed => _disposed;

  void _checkIsolate(String action) {
    if (Isolate.current != _ownerIsolate) {
      throw StateError('NveDirectOsModules.$action called from non-owning isolate');
    }
  }

  /// Associates [session] with this container so [unregisterAll] / [dispose] fail fast with
  /// [StateError] if [session] still holds an attached app surface.
  void trackSession(RuntimeSession session) {
    _checkIsolate('trackSession');
    if (!session.isDisposed) {
      _boundSessions.add(session);
    }
  }

  /// Removes [session] from the active-session teardown guard.
  void untrackSession(RuntimeSession session) {
    _checkIsolate('untrackSession');
    _boundSessions.remove(session);
  }

  void _assertNoAttachedBoundSessions(String action) {
    _boundSessions.removeWhere((s) => s.isDisposed);
    for (final session in _boundSessions) {
      final (sid, gen) = session.directSurfaceToken();
      if (sid != 0) {
        throw StateError(
          'NveDirectOsModules.$action called while a bound RuntimeSession still has an attached '
          'app (surfaceId=$sid, reloadGen=$gen). Detach or dispose all bound RuntimeSession / '
          'NveCanvasController instances before tearing down NveDirectOsModules to avoid '
          'deadlocking DirectHostRegistry.unregister_and_wait on the owning isolate.',
        );
      }
    }
  }

  /// Registers all 6 OS module leaves onto [api], binds [RuntimeApi.directEventSink], seeds
  /// retained `theme_changed` & `locale_changed` snapshots, and starts Flutter observers.
  ///
  /// Rolls back cleanly if any module fails registration.
  int registerAll(
    RuntimeApi api, {
    bool seedRetained = true,
    NveSurfaceToken? target,
  }) {
    _checkIsolate('registerAll');
    if (_disposed) {
      throw StateError('NveDirectOsModules has been disposed');
    }
    if (_registered) {
      return ModStatus.ok.code;
    }

    final regFn = api.registerHostOps;
    final unregFn = api.unregisterHostOps;
    final sink = api.directEventSink;

    try {
      final clip = ClipboardHostRegistration(clipboard);
      _clipboardReg = clip;
      var rc = clip.registerWith(regFn, unregFn: unregFn);
      if (rc < 0) {
        _teardownRegistrations();
        return rc;
      }

      final fs = FilesystemHostRegistration(filesystem);
      _filesystemReg = fs;
      rc = fs.registerWith(regFn, unregFn: unregFn);
      if (rc < 0) {
        _teardownRegistrations();
        return rc;
      }

      final sec = SecureStoreHostRegistration(secureStore);
      _secureStoreReg = sec;
      rc = sec.registerWith(regFn, unregFn: unregFn);
      if (rc < 0) {
        _teardownRegistrations();
        return rc;
      }

      final lnk = LinkingHostRegistration(linking);
      _linkingReg = lnk;
      rc = lnk.registerWith(regFn, unregFn: unregFn);
      if (rc < 0) {
        _teardownRegistrations();
        return rc;
      }

      final env = sys_env.SystemEnvHostRegistration(systemEnv);
      _systemEnvReg = env;
      rc = env.registerWith(regFn, unregFn: unregFn);
      if (rc < 0) {
        _teardownRegistrations();
        return rc;
      }

      final hap = HapticsHostRegistration(haptics);
      _hapticsReg = hap;
      rc = hap.registerWith(regFn, unregFn: unregFn);
      if (rc < 0) {
        _teardownRegistrations();
        return rc;
      }

      linking.attachEventSink(sink);
      final seedRc = systemEnv.attachEventSink(
        sink,
        seedRetained: seedRetained,
        target: target,
      );
      if (seedRc < 0) {
        _teardownRegistrations();
        return seedRc;
      }

      flutterLinking?.startListening(linking);
      flutterSystemEnv?.startObserving(systemEnv);
      _registered = true;
      return ModStatus.ok.code;
    } on Object {
      _teardownRegistrations();
      rethrow;
    }
  }

  /// Registers all 6 leaves onto [session]'s underlying [RuntimeApi] and tracks [session] for
  /// fail-fast teardown ordering checks.
  int registerOnSession(
    RuntimeSession session, {
    bool seedRetained = true,
    NveSurfaceToken? target,
  }) {
    final rc = registerAll(session.api, seedRetained: seedRetained, target: target);
    if (rc >= 0 && !session.isDisposed) {
      _boundSessions.add(session);
    }
    return rc;
  }

  /// Registers all 6 leaves onto [controller]'s underlying [RuntimeSession] / [RuntimeApi].
  int registerOnController(
    NveCanvasController controller, {
    bool seedRetained = true,
    NveSurfaceToken? target,
  }) =>
      registerOnSession(controller.session, seedRetained: seedRetained, target: target);

  void _teardownRegistrations() {
    _registered = false;
    flutterSystemEnv?.stopObserving();
    flutterLinking?.stopListening();
    systemEnv.detachEventSink();
    linking.detachEventSink();

    _hapticsReg?.close();
    _hapticsReg = null;
    _systemEnvReg?.close();
    _systemEnvReg = null;
    _linkingReg?.close();
    _linkingReg = null;
    _secureStoreReg?.close();
    _secureStoreReg = null;
    _filesystemReg?.close();
    _filesystemReg = null;
    _clipboardReg?.close();
    _clipboardReg = null;
  }

  /// Stops Flutter observers, detaches push-event sinks, and unregisters & closes all 6 native
  /// ops tables in reverse registration order. Idempotent; allows a subsequent [registerAll]
  /// unless [dispose] has been called.
  ///
  /// Throws [StateError] without altering registration state if called from a non-owning isolate
  /// or while any tracked [RuntimeSession] still has an attached app surface.
  void unregisterAll() {
    _checkIsolate('unregisterAll');
    if (_registered) {
      _assertNoAttachedBoundSessions('unregisterAll');
    }
    _boundSessions.clear();
    _teardownRegistrations();
  }

  /// Permanently unregisters all 6 OS module leaves and releases all native callbacks/memory.
  ///
  /// Checks owning-isolate affinity and active tracked sessions before marking this container
  /// permanently disposed so a rejected call never leaks native resources.
  void dispose() {
    _checkIsolate('dispose');
    if (_disposed) {
      return;
    }
    unregisterAll();
    _disposed = true;
  }

  /// Forwards an incoming deep-link URL string into `DirectEventHub` (`url_received`).
  int onUrlOpened(String url, {NveSurfaceToken? target}) => linking.onUrlOpened(url, target: target);

  /// Forwards an incoming deep-link [Uri] into `DirectEventHub` (`url_received`).
  int handleIncomingUrl(Uri uri, {NveSurfaceToken? target}) =>
      linking.handleIncomingUrl(uri.toString(), target: target);

  /// Re-snapshots and pushes the current system theme into `DirectEventHub`.
  int notifyThemeChanged({NveSurfaceToken? target}) => systemEnv.notifyThemeChanged(target: target);

  /// Re-snapshots and pushes the current system locale into `DirectEventHub`.
  int notifyLocaleChanged({NveSurfaceToken? target}) => systemEnv.notifyLocaleChanged(target: target);

  /// Waits for all in-flight asynchronous platform-channel calls across Flutter adapters to settle.
  Future<void> flushPendingAdapters() async {
    await Future.wait<void>(<Future<void>>[
      if (flutterClipboard case final c?) c.flushPending(),
      if (methodChannelFilePicker case final p?) p.flushPending(),
      if (flutterHaptics case final h?) h.flushPending(),
      if (flutterLinking case final l?) l.flushPending(),
    ]);
  }
}
