import 'dart:ffi' as ffi;
import 'dart:typed_data';

import 'package:nativeview_app_scene_dart/nativeview_app_scene_dart.dart';
import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:test/test.dart';

typedef _CapabilitiesDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  ffi.Pointer<NvHybridAppSceneCapabilities>,
);
typedef _SetAppPresenceDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  int,
);
typedef _SetAppProgressDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  ffi.Pointer<ffi.Uint8>,
  int,
);
typedef _SetAppBadgeDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  int,
  ffi.Pointer<ffi.Uint8>,
  int,
);
typedef _SetSurfaceBoundsDart = int Function(
  ffi.Pointer<ffi.Void>,
  NvSurfaceToken,
  int,
  NvHybridScreenRect,
);

final class _FakeAppSceneHost implements AppSceneProvider {
  AppPresence? lastPresence;
  String? lastBadge;
  AppProgress? lastProgress;
  bool badgeCleared = false;
  final Map<int, ScreenRect> boundsBySurface = <int, ScreenRect>{};

  @override
  AppSceneCapabilities capabilities(NvSurfaceToken surface) =>
      const AppSceneCapabilities(
        supportsMultiSurface: true,
        supportsAccessoryMode: true,
        supportsAnchoredFlyout: true,
        supportsStatusItemAnchor: true,
        supportsGlobalPositioning: true,
        supportsSheet: true,
        supportsPip: false,
        supportsBackdropMaterial: true,
        supportsAppBadge: true,
        reserved0: 0,
        reserved1: 0,
        reserved2: 0,
      );

  @override
  void setAppPresence(NvSurfaceToken surface, AppPresence presence) {
    lastPresence = presence;
  }

  @override
  void setAppBadge(NvSurfaceToken surface, String? label) {
    lastBadge = label;
    badgeCleared = label == null;
  }

  @override
  void setAppProgress(NvSurfaceToken surface, AppProgress progress) => lastProgress = progress;

  @override
  void requestAppQuit(NvSurfaceToken surface) {}

  @override
  int openSurface(NvSurfaceToken surface, SurfaceOpenSpec spec) => 11;

  @override
  int? toggleSurface(NvSurfaceToken surface, SurfaceOpenSpec spec) => 11;

  @override
  void closeSurface(NvSurfaceToken surface, int surfaceId, bool force) {}

  @override
  void focusSurface(NvSurfaceToken surface, int surfaceId) {}

  @override
  void setSurfaceTitle(NvSurfaceToken surface, int surfaceId, String title) {}

  @override
  void setSurfaceBounds(NvSurfaceToken surface, int surfaceId, ScreenRect bounds) {
    boundsBySurface[surfaceId] = bounds;
  }

  @override
  void setSurfaceState(NvSurfaceToken surface, int surfaceId, SceneState state) {}

  @override
  void reanchorFlyout(NvSurfaceToken surface, FlyoutReanchorSpec spec) {}

  @override
  void respondCloseRequest(NvSurfaceToken surface, int surfaceId, bool allow) {}

  @override
  List<DisplayInfo> listDisplays(NvSurfaceToken surface) => const <DisplayInfo>[];
}

void main() {
  test('AppSceneHostRegistration binds vtable, invokes C thunks, and closes cleanly', () {
    final host = _FakeAppSceneHost();
    final reg = AppSceneHostRegistration(host);
    addTearDown(reg.close);

    final ops = reg.opsPointer;
    expect(ops.ref.header.interfaceId, AppSceneHostRegistration.serviceId);
    expect(ops.ref.header.abiVersion, nvDirectAbiVersion);

    final surface = nvSurfaceToken(surfaceId: 1, reloadGen: 1);

    // Capabilities C-ABI struct round-trip.
    final capsPtr = NativeHeap.zeroed<NvHybridAppSceneCapabilities>(
      ffi.sizeOf<NvHybridAppSceneCapabilities>(),
    );
    addTearDown(() => NativeHeap.free(capsPtr));
    final capsFn = ops.ref.capabilities.asFunction<_CapabilitiesDart>();
    expect(capsFn(ops.ref.hostCtx, surface, capsPtr), ModStatus.ok.code);
    final caps = capsPtr.ref.toDart();
    expect(caps.supportsMultiSurface, isTrue);
    expect(caps.supportsAnchoredFlyout, isTrue);
    expect(caps.supportsPip, isFalse);

    // setAppPresence enum discriminant dispatch.
    final presenceFn = ops.ref.setAppPresence.asFunction<_SetAppPresenceDart>();
    expect(presenceFn(ops.ref.hostCtx, surface, AppPresence.accessory.rawValue), ModStatus.ok.code);
    expect(host.lastPresence, AppPresence.accessory);

    final progressFn = ops.ref.setAppProgress.asFunction<_SetAppProgressDart>();
    for (final value in const <AppProgress>[
      AppProgressNormal(15), AppProgressError(100), AppProgressWarning(0),
      AppProgressIndeterminate(), AppProgressClear(),
    ]) {
      HybridArena.using<void>((arena) {
        final wire = WireWriter();
        value.encodeWire(wire);
        final data = arena.bufferSlice(wire.toBytes());
        expect(progressFn(ops.ref.hostCtx, surface, data.ptr, data.len), ModStatus.ok.code);
      });
      expect(host.lastProgress, value);
    }

    // setAppBadge Option<String> Some + None dispatch.
    final badgeFn = ops.ref.setAppBadge.asFunction<_SetAppBadgeDart>();
    HybridArena.using<void>((arena) {
      final slice = arena.bufferSlice(Uint8List.fromList('9+'.codeUnits));
      expect(badgeFn(ops.ref.hostCtx, surface, 1, slice.ptr, slice.len), ModStatus.ok.code);
    });
    expect(host.lastBadge, '9+');
    expect(badgeFn(ops.ref.hostCtx, surface, 0, ffi.nullptr, 0), ModStatus.ok.code);
    expect(host.badgeCleared, isTrue);

    // setSurfaceBounds C-ABI struct in-param round-trip.
    final boundsFn = ops.ref.setSurfaceBounds.asFunction<_SetSurfaceBoundsDart>();
    const rect = ScreenRect(x: 64.0, y: 48.0, width: 800.0, height: 600.0);
    expect(boundsFn(ops.ref.hostCtx, surface, 42, rect.toAbi()), ModStatus.ok.code);
    final saved = host.boundsBySurface[42];
    expect(saved, isNotNull);
    expect(saved!.width, closeTo(800.0, 1e-6));
    expect(saved.height, closeTo(600.0, 1e-6));

    reg.close();
    expect(reg.isClosed, isTrue);
  });
}
