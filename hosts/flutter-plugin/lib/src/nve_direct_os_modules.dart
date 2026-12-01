/// Thin Flutter host lifecycle binder registering all 6 Direct-FFI OS module leaves
/// (`packages/modules/{clipboard,filesystem,haptics,linking,secure-store,system-env}/dart`, or
/// native `libnve_os_modules` C-ABI ops for clipboard/haptics/secure-store when loaded)
/// onto `NveRuntimeApi` v8.
library;

import 'dart:ffi' as ffi;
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
import 'native_os_modules_ffi.dart';
import 'nve_canvas_controller.dart';

/// Lifecycle container wiring all 6 Direct-FFI OS module leaves into `libnve_runtime` v8.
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
    this.nativeOsModules,
    required this.usesNativeClipboard,
    required this.usesNativeHaptics,
    required this.usesNativeSecureStore,
    this.nativeClipboardPasteboardName,
  });

  factory NveDirectOsModules({
    bool bindFlutterAdapters = true,
    NativeOsModulesLibrary? osModulesLibrary,
    String? osModulesLibraryPath,
    bool autoProbeProcessOsModules = true,
    String? nativeClipboardPasteboardName,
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
    final resolvedNative = osModulesLibrary ??
        (osModulesLibraryPath != null && osModulesLibraryPath.isNotEmpty
            ? NativeOsModulesLibrary.open(osModulesLibraryPath)
            : (autoProbeProcessOsModules ? NativeOsModulesLibrary.tryProbeProcess() : null));
    final useNativeClip = resolvedNative != null && clipboardAdapter == null;
    final useNativeHap = resolvedNative != null && hapticsAdapter == null;
    final useNativeSec = resolvedNative != null && secureStoreBackend == null;

    final defaultClipboard = bindFlutterAdapters && !useNativeClip && clipboardAdapter == null
        ? FlutterClipboardAdapter(onAsyncError: onAdapterAsyncError)
        : null;
    final defaultPicker = bindFlutterAdapters && filePickerDelegate == null && attachMethodChannelFilePicker
        ? MethodChannelFilePickerDelegate(onAsyncError: onAdapterAsyncError)
        : null;
    final defaultHaptics = bindFlutterAdapters && !useNativeHap && hapticsAdapter == null
        ? FlutterHapticsAdapter(onAsyncError: onAdapterAsyncError)
        : null;
    final defaultLinking = bindFlutterAdapters && linkingAdapter == null
        ? FlutterLinkingAdapter(enableChannelLauncher: enableLinkingChannelLauncher, onAsyncError: onAdapterAsyncError)
        : null;
    final defaultSystemEnv = bindFlutterAdapters && systemEnvProvider == null
        ? FlutterSystemEnvObserver(accentRgba: accentRgba)
        : null;

    final linking = DartLinkingHost(adapter: linkingAdapter ?? defaultLinking);
    if (launchUrl != null) linking.deliverLaunchUrl(launchUrl);
    return NveDirectOsModules._(
      clipboard: DartClipboardHost(adapter: clipboardAdapter ?? defaultClipboard),
      filesystem: DartFilesystemHost(standardPathResolver: standardPathResolver, pickerDelegate: filePickerDelegate ?? defaultPicker),
      haptics: DartHapticsHost(adapter: hapticsAdapter ?? defaultHaptics),
      linking: linking,
      secureStore: DartSecureStoreHost(backend: secureStoreBackend),
      systemEnv: sys_env.DartSystemEnvHost(provider: systemEnvProvider ?? defaultSystemEnv),
      flutterClipboard: defaultClipboard ?? (clipboardAdapter is FlutterClipboardAdapter ? clipboardAdapter : null),
      methodChannelFilePicker: defaultPicker ?? (filePickerDelegate is MethodChannelFilePickerDelegate ? filePickerDelegate : null),
      flutterHaptics: defaultHaptics ?? (hapticsAdapter is FlutterHapticsAdapter ? hapticsAdapter : null),
      flutterLinking: defaultLinking ?? (linkingAdapter is FlutterLinkingAdapter ? linkingAdapter : null),
      flutterSystemEnv: defaultSystemEnv ?? (systemEnvProvider is FlutterSystemEnvObserver ? systemEnvProvider : null),
      nativeOsModules: resolvedNative,
      usesNativeClipboard: useNativeClip,
      usesNativeHaptics: useNativeHap,
      usesNativeSecureStore: useNativeSec,
      nativeClipboardPasteboardName: nativeClipboardPasteboardName,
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
  final NativeOsModulesLibrary? nativeOsModules;
  final bool usesNativeClipboard;
  final bool usesNativeHaptics;
  final bool usesNativeSecureStore;
  final String? nativeClipboardPasteboardName;
  final Set<RuntimeSession> _boundSessions = <RuntimeSession>{};
  final List<void Function()> _closers = <void Function()>[];
  bool _registered = false;
  bool _disposed = false;

  bool get isRegistered => _registered && !_disposed;
  bool get isDisposed => _disposed;

  void _checkIsolate(String action) {
    if (Isolate.current != _ownerIsolate) throw StateError('NveDirectOsModules.$action called from non-owning isolate');
  }

  void trackSession(RuntimeSession session) {
    _checkIsolate('trackSession');
    if (!session.isDisposed) _boundSessions.add(session);
  }

  void untrackSession(RuntimeSession session) {
    _checkIsolate('untrackSession');
    _boundSessions.remove(session);
  }

  void _assertNoAttachedBoundSessions(String action) {
    _boundSessions.removeWhere((s) => s.isDisposed);
    for (final session in _boundSessions) {
      final (sid, gen) = session.directSurfaceToken();
      if (sid != 0) {
        throw StateError('NveDirectOsModules.$action called while a bound RuntimeSession has an attached app (surfaceId=$sid, reloadGen=$gen).');
      }
    }
  }

  int _track(int rc, void Function() close) {
    _closers.add(close);
    return rc;
  }

  int registerAll(RuntimeApi api, {bool seedRetained = true, NveSurfaceToken? target}) {
    _checkIsolate('registerAll');
    if (_disposed) throw StateError('NveDirectOsModules has been disposed');
    if (_registered) return ModStatus.ok.code;

    final regFn = api.registerHostOps, unregFn = api.unregisterHostOps, sink = api.directEventSink, native = nativeOsModules;
    int regNative(int id, Key64 hash, int size, ffi.Pointer<ffi.Void> ops, void Function(ffi.Pointer<ffi.Void>) destroy) {
      final h = NativeOsOpsRegistration(serviceId: id, schemaHash: hash, structSize: size, opsPointer: ops, destroy: destroy);
      return _track(h.registerWith(regFn, unregFn: unregFn), h.close);
    }

    try {
      final steps = <int Function()>[
        () {
          if (usesNativeClipboard && native != null) {
            return regNative(ClipboardHostRegistration.serviceId, ClipboardHostRegistration.schemaHash, ffi.sizeOf<NveModClipboardHostOps>(), native.createClipboard(pasteboardName: nativeClipboardPasteboardName), native.destroyClipboard);
          }
          final r = ClipboardHostRegistration(clipboard);
          return _track(r.registerWith(regFn, unregFn: unregFn), r.close);
        },
        () {
          final r = FilesystemHostRegistration(filesystem);
          return _track(r.registerWith(regFn, unregFn: unregFn), r.close);
        },
        () {
          if (usesNativeSecureStore && native != null) {
            return regNative(SecureStoreHostRegistration.serviceId, SecureStoreHostRegistration.schemaHash, ffi.sizeOf<NveModSecureStoreHostOps>(), native.createSecureStore(), native.destroySecureStore);
          }
          final r = SecureStoreHostRegistration(secureStore);
          return _track(r.registerWith(regFn, unregFn: unregFn), r.close);
        },
        () {
          final r = LinkingHostRegistration(linking);
          return _track(r.registerWith(regFn, unregFn: unregFn), r.close);
        },
        () {
          final r = sys_env.SystemEnvHostRegistration(systemEnv);
          return _track(r.registerWith(regFn, unregFn: unregFn), r.close);
        },
        () {
          if (usesNativeHaptics && native != null) {
            return regNative(HapticsHostRegistration.serviceId, HapticsHostRegistration.schemaHash, ffi.sizeOf<NveModHapticsHostOps>(), native.createHaptics(), native.destroyHaptics);
          }
          final r = HapticsHostRegistration(haptics);
          return _track(r.registerWith(regFn, unregFn: unregFn), r.close);
        },
      ];

      for (final step in steps) {
        final rc = step();
        if (rc < 0) {
          _teardownRegistrations();
          return rc;
        }
      }
      linking.attachEventSink(sink);
      final seedRc = systemEnv.attachEventSink(sink, seedRetained: seedRetained, target: target);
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

  int registerOnSession(RuntimeSession session, {bool seedRetained = true, NveSurfaceToken? target}) {
    final rc = registerAll(session.api, seedRetained: seedRetained, target: target);
    if (rc >= 0 && !session.isDisposed) _boundSessions.add(session);
    return rc;
  }

  int registerOnController(NveCanvasController controller, {bool seedRetained = true, NveSurfaceToken? target}) =>
      registerOnSession(controller.session, seedRetained: seedRetained, target: target);

  void _teardownRegistrations() {
    _registered = false;
    flutterSystemEnv?.stopObserving();
    flutterLinking?.stopListening();
    systemEnv.detachEventSink();
    linking.detachEventSink();
    for (var i = _closers.length - 1; i >= 0; --i) {
      _closers[i]();
    }
    _closers.clear();
  }

  void unregisterAll() {
    _checkIsolate('unregisterAll');
    if (_registered) _assertNoAttachedBoundSessions('unregisterAll');
    _boundSessions.clear();
    _teardownRegistrations();
  }

  void dispose() {
    _checkIsolate('dispose');
    if (_disposed) return;
    unregisterAll();
    _disposed = true;
  }

  int onUrlOpened(String url, {NveSurfaceToken? target}) => linking.onUrlOpened(url, target: target);
  int handleIncomingUrl(Uri uri, {NveSurfaceToken? target}) => linking.handleIncomingUrl(uri.toString(), target: target);
  int notifyThemeChanged({NveSurfaceToken? target}) => systemEnv.notifyThemeChanged(target: target);
  int notifyLocaleChanged({NveSurfaceToken? target}) => systemEnv.notifyLocaleChanged(target: target);

  Future<void> flushPendingAdapters() => Future.wait<void>(<Future<void>>[
        if (flutterClipboard case final c?) c.flushPending(),
        if (methodChannelFilePicker case final p?) p.flushPending(),
        if (flutterHaptics case final h?) h.flushPending(),
        if (flutterLinking case final l?) l.flushPending(),
      ]);
}
