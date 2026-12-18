/// Thin Flutter host lifecycle binder registering all 6 Direct-FFI OS module leaves
/// (`packages/modules/{clipboard,filesystem,haptics,linking,secure-store,system-env}/dart`, or
/// native `libnv_os_modules` C-ABI ops when loaded) onto `NvRuntimeApi` v8.
library;

import 'dart:ffi' as ffi;
import 'dart:isolate' show Isolate;

import 'package:nativeview_clipboard_dart/nativeview_clipboard_dart.dart';
import 'package:nativeview_filesystem_dart/nativeview_filesystem_dart.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_haptics_dart/nativeview_haptics_dart.dart';
import 'package:nativeview_linking_dart/nativeview_linking_dart.dart';
import 'package:nativeview_secure_store_dart/nativeview_secure_store_dart.dart';
import 'package:nativeview_splash_dart/nativeview_splash_dart.dart';
import 'package:nativeview_system_env_dart/nativeview_system_env_dart.dart' as sys_env;

import 'adapters/clipboard.dart';
import 'adapters/common.dart';
import 'adapters/filesystem.dart';
import 'adapters/haptics.dart';
import 'adapters/linking.dart';
import 'adapters/splash.dart';
import 'adapters/system_env.dart';
import 'native_os_modules_ffi.dart';

/// Lifecycle container wiring all 6 Direct-FFI OS module leaves into `libnv_runtime` v8.
final class NvDirectOsModules {
  NvDirectOsModules._({
    required this.clipboard,
    required this.filesystem,
    required this.haptics,
    required this.linking,
    required this.secureStore,
    required this.splash,
    required this.systemEnv,
    this.flutterClipboard,
    this.methodChannelFilePicker,
    this.flutterHaptics,
    this.flutterLinking,
    this.flutterSplash,
    this.flutterSystemEnv,
    this.nativeOsModules,
    required this.usesNativeClipboard,
    required this.usesNativeFilesystem,
    required this.usesNativeHaptics,
    required this.usesNativeLinking,
    required this.usesNativeSecureStore,
    required this.usesNativeSystemEnv,
    this.nativeClipboardPasteboardName,
    String? initialLaunchUrl,
  }) : _pendingNativeLaunchUrl = initialLaunchUrl;

  factory NvDirectOsModules({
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
    SplashPlatformAdapter? splashAdapter,
    sys_env.SystemEnvSnapshotProvider? systemEnvProvider,
    int accentRgba = sys_env.defaultSystemAccentRgba,
    DirectAdapterAsyncErrorHandler? onAdapterAsyncError,
  }) {
    final resolvedNative = osModulesLibrary ??
        (osModulesLibraryPath != null && osModulesLibraryPath.isNotEmpty
            ? NativeOsModulesLibrary.open(osModulesLibraryPath)
            : (autoProbeProcessOsModules ? NativeOsModulesLibrary.tryProbeProcess() : null));
    final useNativeClip = resolvedNative != null && clipboardAdapter == null;
    final useNativeFs = resolvedNative != null && standardPathResolver == null && filePickerDelegate == null;
    final useNativeHap = resolvedNative != null && hapticsAdapter == null;
    final useNativeLink = resolvedNative != null && linkingAdapter == null;
    final useNativeSec = resolvedNative != null && secureStoreBackend == null;
    final useNativeSys = resolvedNative != null && systemEnvProvider == null;

    final defaultClipboard = bindFlutterAdapters && !useNativeClip && clipboardAdapter == null
        ? FlutterClipboardAdapter(onAsyncError: onAdapterAsyncError)
        : null;
    final defaultPicker = bindFlutterAdapters && !useNativeFs && filePickerDelegate == null && attachMethodChannelFilePicker
        ? MethodChannelFilePickerDelegate(onAsyncError: onAdapterAsyncError)
        : null;
    final defaultHaptics = bindFlutterAdapters && !useNativeHap && hapticsAdapter == null
        ? FlutterHapticsAdapter(onAsyncError: onAdapterAsyncError)
        : null;
    final defaultLinking = bindFlutterAdapters && !useNativeLink && linkingAdapter == null
        ? FlutterLinkingAdapter(enableChannelLauncher: enableLinkingChannelLauncher, onAsyncError: onAdapterAsyncError)
        : null;
    final defaultSystemEnv = bindFlutterAdapters && !useNativeSys && systemEnvProvider == null
        ? FlutterSystemEnvObserver(accentRgba: accentRgba)
        : null;
    final defaultSplash = bindFlutterAdapters && splashAdapter == null ? FlutterSplashAdapter() : null;

    final linking = DartLinkingHost(adapter: linkingAdapter ?? defaultLinking);
    if (launchUrl != null && !useNativeLink) linking.deliverLaunchUrl(launchUrl);
    return NvDirectOsModules._(
      clipboard: DartClipboardHost(adapter: clipboardAdapter ?? defaultClipboard),
      filesystem: DartFilesystemHost(standardPathResolver: standardPathResolver, pickerDelegate: filePickerDelegate ?? defaultPicker),
      haptics: DartHapticsHost(adapter: hapticsAdapter ?? defaultHaptics),
      linking: linking,
      secureStore: DartSecureStoreHost(backend: secureStoreBackend),
      splash: DartSplashHost(adapter: splashAdapter ?? defaultSplash),
      systemEnv: sys_env.DartSystemEnvHost(provider: systemEnvProvider ?? defaultSystemEnv),
      flutterClipboard: defaultClipboard ?? (clipboardAdapter is FlutterClipboardAdapter ? clipboardAdapter : null),
      methodChannelFilePicker: defaultPicker ?? (filePickerDelegate is MethodChannelFilePickerDelegate ? filePickerDelegate : null),
      flutterHaptics: defaultHaptics ?? (hapticsAdapter is FlutterHapticsAdapter ? hapticsAdapter : null),
      flutterLinking: defaultLinking ?? (linkingAdapter is FlutterLinkingAdapter ? linkingAdapter : null),
      flutterSplash: defaultSplash ?? (splashAdapter is FlutterSplashAdapter ? splashAdapter : null),
      flutterSystemEnv: defaultSystemEnv ?? (systemEnvProvider is FlutterSystemEnvObserver ? systemEnvProvider : null),
      nativeOsModules: resolvedNative,
      usesNativeClipboard: useNativeClip,
      usesNativeFilesystem: useNativeFs,
      usesNativeHaptics: useNativeHap,
      usesNativeLinking: useNativeLink,
      usesNativeSecureStore: useNativeSec,
      usesNativeSystemEnv: useNativeSys,
      nativeClipboardPasteboardName: nativeClipboardPasteboardName,
      initialLaunchUrl: useNativeLink ? launchUrl : null,
    );
  }

  final Isolate _ownerIsolate = Isolate.current;
  final DartClipboardHost clipboard;
  final DartFilesystemHost filesystem;
  final DartHapticsHost haptics;
  final DartLinkingHost linking;
  final DartSecureStoreHost secureStore;
  final DartSplashHost splash;
  final sys_env.DartSystemEnvHost systemEnv;
  final FlutterClipboardAdapter? flutterClipboard;
  final MethodChannelFilePickerDelegate? methodChannelFilePicker;
  final FlutterHapticsAdapter? flutterHaptics;
  final FlutterLinkingAdapter? flutterLinking;
  final FlutterSplashAdapter? flutterSplash;
  final FlutterSystemEnvObserver? flutterSystemEnv;
  final NativeOsModulesLibrary? nativeOsModules;
  final bool usesNativeClipboard;
  final bool usesNativeFilesystem;
  final bool usesNativeHaptics;
  final bool usesNativeLinking;
  final bool usesNativeSecureStore;
  final bool usesNativeSystemEnv;
  final String? nativeClipboardPasteboardName;
  String? _pendingNativeLaunchUrl;
  ffi.Pointer<ffi.Void>? _nativeLinkingOps;
  ffi.Pointer<ffi.Void>? _nativeSystemEnvOps;
  final Set<RuntimeSession> _boundSessions = <RuntimeSession>{};
  final List<void Function()> _closers = <void Function()>[];
  bool _registered = false;
  bool _disposed = false;

  bool get isRegistered => _registered && !_disposed;
  bool get isDisposed => _disposed;

  void _checkIsolate(String action) {
    if (Isolate.current != _ownerIsolate) throw StateError('NvDirectOsModules.$action called from non-owning isolate');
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
        throw StateError('NvDirectOsModules.$action called while a bound RuntimeSession has an attached app (surfaceId=$sid, reloadGen=$gen).');
      }
    }
  }

  int _track(int rc, void Function() close) {
    _closers.add(close);
    return rc;
  }

  int registerAll(RuntimeApi api, {bool seedRetained = true, NvSurfaceToken? target}) {
    _checkIsolate('registerAll');
    if (_disposed) throw StateError('NvDirectOsModules has been disposed');
    if (_registered) return ModStatus.ok.code;

    final regFn = api.registerHostOps, unregFn = api.unregisterHostOps, sink = api.directEventSink, native = nativeOsModules;
    int regNative(int id, Key64 hash, int size, ffi.Pointer<ffi.Void> ops, void Function(ffi.Pointer<ffi.Void>) destroy) {
      final h = NativeOsOpsRegistration(serviceId: id, schemaHash: hash, structSize: size, opsPointer: ops, destroy: destroy);
      return _track(h.registerWith(regFn, unregFn: unregFn), h.close);
    }

    try {
      final steps = <int Function()>[
        () => usesNativeClipboard && native != null
            ? regNative(ClipboardHostRegistration.serviceId, ClipboardHostRegistration.schemaHash, ffi.sizeOf<NvModClipboardHostOps>(), native.createClipboard(pasteboardName: nativeClipboardPasteboardName), native.destroyClipboard)
            : () { final r = ClipboardHostRegistration(clipboard); return _track(r.registerWith(regFn, unregFn: unregFn), r.close); }(),
        () => usesNativeFilesystem && native != null
            ? regNative(FilesystemHostRegistration.serviceId, FilesystemHostRegistration.schemaHash, ffi.sizeOf<NvModFilesystemHostOps>(), native.createFilesystem(), native.destroyFilesystem)
            : () { final r = FilesystemHostRegistration(filesystem); return _track(r.registerWith(regFn, unregFn: unregFn), r.close); }(),
        () => usesNativeSecureStore && native != null
            ? regNative(SecureStoreHostRegistration.serviceId, SecureStoreHostRegistration.schemaHash, ffi.sizeOf<NvModSecureStoreHostOps>(), native.createSecureStore(), native.destroySecureStore)
            : () { final r = SecureStoreHostRegistration(secureStore); return _track(r.registerWith(regFn, unregFn: unregFn), r.close); }(),
        () => usesNativeLinking && native != null
            ? regNative(LinkingHostRegistration.serviceId, LinkingHostRegistration.schemaHash, ffi.sizeOf<NvModLinkingHostOps>(), _nativeLinkingOps = native.createLinking(), native.destroyLinking)
            : () { final r = LinkingHostRegistration(linking); return _track(r.registerWith(regFn, unregFn: unregFn), r.close); }(),
        () => usesNativeSystemEnv && native != null
            ? regNative(sys_env.SystemEnvHostRegistration.serviceId, sys_env.SystemEnvHostRegistration.schemaHash, ffi.sizeOf<sys_env.NvModSystemEnvHostOps>(), _nativeSystemEnvOps = native.createSystemEnv(), native.destroySystemEnv)
            : () { final r = sys_env.SystemEnvHostRegistration(systemEnv); return _track(r.registerWith(regFn, unregFn: unregFn), r.close); }(),
        () => usesNativeHaptics && native != null
            ? regNative(HapticsHostRegistration.serviceId, HapticsHostRegistration.schemaHash, ffi.sizeOf<NvModHapticsHostOps>(), native.createHaptics(), native.destroyHaptics)
            : () { final r = HapticsHostRegistration(haptics); return _track(r.registerWith(regFn, unregFn: unregFn), r.close); }(),
        () { final r = SplashHostRegistration(splash); return _track(r.registerWith(regFn, unregFn: unregFn), r.close); },
      ];

      for (final step in steps) {
        final rc = step();
        if (rc < 0) {
          _teardownRegistrations();
          return rc;
        }
      }
      if (usesNativeLinking && native != null && _nativeLinkingOps != null) {
        native.linkingSetEventSink(_nativeLinkingOps!, sink);
        if (_pendingNativeLaunchUrl case final url?) {
          _pendingNativeLaunchUrl = null;
          native.linkingOnUrlOpened(_nativeLinkingOps!, url);
        }
      } else {
        linking.attachRuntime(api.library);
        linking.attachEventSink(sink);
        flutterLinking?.startListening(linking);
      }
      if (usesNativeSystemEnv && native != null && _nativeSystemEnvOps != null) {
        final seedRc = native.systemEnvStartWatching(_nativeSystemEnvOps!, sink, seedRetained: seedRetained, target: target);
        if (seedRc < 0) {
          _teardownRegistrations();
          return seedRc;
        }
      } else {
        final seedRc = systemEnv.attachEventSink(sink, seedRetained: seedRetained, target: target);
        if (seedRc < 0) {
          _teardownRegistrations();
          return seedRc;
        }
        flutterSystemEnv?.startObserving(systemEnv);
      }
      _registerDefaultProviders();
      _registered = true;
      return ModStatus.ok.code;
    } on Object {
      _teardownRegistrations();
      rethrow;
    }
  }

  void _registerDefaultProviders() {
    clipboard.registerDefault();
    filesystem.registerDefault();
    haptics.registerDefault();
    linking.registerDefault();
    secureStore.registerDefault();
    splash.registerDefault();
    systemEnv.registerDefault();
  }

  void _unregisterDefaultProviders() {
    for (final sid in <int>[
      ClipboardDirectConstants.serviceId,
      FilesystemDirectConstants.serviceId,
      HapticsDirectConstants.serviceId,
      LinkingDirectConstants.serviceId,
      SecureStoreDirectConstants.serviceId,
      SplashDirectConstants.serviceId,
      sys_env.SystemEnvDirectConstants.serviceId,
    ]) {
      NvServiceRegistry.unregisterProvider(sid);
    }
  }

  int registerOnSession(RuntimeSession session, {bool seedRetained = true, NvSurfaceToken? target}) {
    final rc = registerAll(session.api, seedRetained: seedRetained, target: target);
    if (rc >= 0 && !session.isDisposed) _boundSessions.add(session);
    return rc;
  }

  int registerOnController(NvCanvasController controller, {bool seedRetained = true, NvSurfaceToken? target}) =>
      registerOnSession(controller.session, seedRetained: seedRetained, target: target);

  void _teardownRegistrations() {
    _registered = false;
    _unregisterDefaultProviders();
    flutterSystemEnv?.stopObserving();
    flutterLinking?.stopListening();
    if (nativeOsModules case final native?) {
      if (_nativeSystemEnvOps case final sysOps?) {
        _nativeSystemEnvOps = null;
        native.systemEnvStopWatching(sysOps);
      }
      if (_nativeLinkingOps case final linkOps?) {
        _nativeLinkingOps = null;
        final emptySink = ffi.Struct.create<NvDirectEventSink>()
          ..sinkCtx = ffi.nullptr
          ..emitFn = ffi.nullptr;
        native.linkingSetEventSink(linkOps, emptySink);
      }
    }
    systemEnv.detachEventSink();
    linking.detachEventSink();
    for (var i = _closers.length - 1; i >= 0; --i) {
      _closers[i]();
    }
    _closers.clear();
    linking.dispose();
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

  int onUrlOpened(String url, {NvSurfaceToken? target}) {
    if (nativeOsModules case final native? when _nativeLinkingOps != null) {
      return native.linkingOnUrlOpened(_nativeLinkingOps!, url, target: target);
    }
    return linking.onUrlOpened(url, target: target);
  }

  int handleIncomingUrl(Uri uri, {NvSurfaceToken? target}) => onUrlOpened(uri.toString(), target: target);

  int notifyThemeChanged({NvSurfaceToken? target}) {
    if (nativeOsModules case final native? when _nativeSystemEnvOps != null) {
      return native.systemEnvNotifyThemeChanged(_nativeSystemEnvOps!, target: target);
    }
    return systemEnv.notifyThemeChanged(target: target);
  }

  int notifyLocaleChanged({NvSurfaceToken? target}) {
    if (nativeOsModules case final native? when _nativeSystemEnvOps != null) {
      return native.systemEnvNotifyLocaleChanged(_nativeSystemEnvOps!, target: target);
    }
    return systemEnv.notifyLocaleChanged(target: target);
  }

  Future<void> flushPendingAdapters() => Future.wait<void>(<Future<void>>[
        if (flutterClipboard case final c?) c.flushPending(),
        if (methodChannelFilePicker case final p?) p.flushPending(),
        if (flutterHaptics case final h?) h.flushPending(),
        if (flutterLinking case final l?) l.flushPending(),
      ]);
}
