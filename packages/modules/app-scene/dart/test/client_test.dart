import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:nativeview_app_scene_dart/nativeview_app_scene_dart.dart';
import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:test/test.dart';

SurfaceOpenSpec _spec(String key, {String title = 'Window'}) => SurfaceOpenSpec(
      surfaceKey: key,
      singleton: true,
      role: SurfaceRole.secondary,
      title: title,
      initialProps: Uint8List(0),
      initialBounds: const ScreenRect(x: 100, y: 80, width: 480, height: 320),
      flags: 0x3,
      parentSurfaceId: 0,
      anchorKind: FlyoutAnchorKind.none,
      anchorId: 0,
      preferredEdge: FlyoutEdge.auto,
      chrome: FlyoutChrome.floatingPanel,
      sizing: FlyoutSizing.fixed,
      dismiss: DismissPolicy.manual,
      material: SurfaceMaterial.opaque,
      hibernateOnDismiss: false,
      followActiveSpace: false,
    );

final class _MemoryAppSceneLocal implements AppSceneLocalProvider {
  int _nextId = 1;
  final Map<int, SurfaceOpenSpec> surfaces = {};
  AppPresence presence = AppPresence.standard;
  AppProgress lastProgress = const AppProgressClear();

  @override
  AppSceneCapabilities capabilities() => const AppSceneCapabilities(
        supportsMultiSurface: true,
        supportsAccessoryMode: true,
        supportsAnchoredFlyout: true,
        supportsStatusItemAnchor: false,
        supportsGlobalPositioning: true,
        supportsSheet: true,
        supportsPip: false,
        supportsBackdropMaterial: false,
        supportsAppBadge: true,
        reserved0: 0,
        reserved1: 0,
        reserved2: 0,
      );

  @override
  void setAppPresence(AppPresence value) => presence = value;

  @override
  void setAppBadge(String? label) {}

  @override
  void setAppProgress(AppProgress progress) => lastProgress = progress;

  @override
  void requestAppQuit() {}

  @override
  int openSurface(SurfaceOpenSpec spec) {
    final id = _nextId++;
    surfaces[id] = spec;
    return id;
  }

  @override
  int? toggleSurface(SurfaceOpenSpec spec) => openSurface(spec);

  @override
  void closeSurface(int surfaceId, bool force) => surfaces.remove(surfaceId);

  @override
  void focusSurface(int surfaceId) {}

  @override
  void setSurfaceTitle(int surfaceId, String title) {}

  @override
  void setSurfaceBounds(int surfaceId, ScreenRect bounds) {}

  @override
  void setSurfaceState(int surfaceId, SceneState state) {}

  @override
  void reanchorFlyout(FlyoutReanchorSpec spec) {}

  @override
  void respondCloseRequest(int surfaceId, bool allow) {}

  @override
  List<DisplayInfo> listDisplays() => const [
        DisplayInfo(
          displayId: 1,
          boundsX: 0,
          boundsY: 0,
          boundsWidth: 1920,
          boundsHeight: 1080,
          workX: 0,
          workY: 25,
          workWidth: 1920,
          workHeight: 1055,
          scaleFactor: 2.0,
          isPrimary: true,
          reserved0: 0,
          reserved1: 0,
          reserved2: 0,
        ),
      ];
}

final class _WireAppSceneTransport implements NvServiceTransport {
  final List<StreamController<NvRawHostEvent>> _subs = [];
  int cancelCount = 0;

  int get activeSubscribers => _subs.length;

  void emitRaw(int eventId, Uint8List payload) {
    final ev = NvRawHostEvent(
      serviceId: AppSceneDirectConstants.serviceId,
      eventId: eventId,
      flags: 0,
      payload: payload,
    );
    for (final c in List<StreamController<NvRawHostEvent>>.from(_subs)) {
      if (!c.isClosed) c.add(ev);
    }
  }

  Future<void> closeAll() async {
    for (final c in List<StreamController<NvRawHostEvent>>.from(_subs)) {
      await c.close();
    }
    _subs.clear();
  }

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    final w = WireWriter();
    if (methodId == AppSceneDirectConstants.methodOpenSurface) {
      w.putU32(7);
      return w.toBytes();
    }
    throw DirectException(ModStatus.unsupported.code, 'unsupported');
  }

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) async {
    throw DirectException(ModStatus.unsupported.code, 'no async');
  }

  @override
  Stream<NvRawHostEvent> events(int serviceId) {
    late final StreamController<NvRawHostEvent> ctrl;
    ctrl = StreamController<NvRawHostEvent>(
      onCancel: () {
        cancelCount += 1;
        _subs.remove(ctrl);
      },
    );
    _subs.add(ctrl);
    return ctrl.stream;
  }
}

void main() {
  tearDown(NvServiceRegistry.clear);

  test('AppSceneClient in-process and default registry', () {
    NvServiceRegistry.clear();
    final provider = _MemoryAppSceneLocal();
    NvServiceRegistry.registerProvider(AppSceneDirectConstants.serviceId, provider);

    final client = AppSceneClient();
    expect(client.capabilities().supportsMultiSurface, isTrue);
    expect(client.listDisplays().length, 1);
    client.setAppProgress(const AppProgressWarning(42));
    expect(provider.lastProgress, const AppProgressWarning(42));
    client.setAppProgress(const AppProgressClear());
    expect(provider.lastProgress, const AppProgressClear());

    final sid = client.openSurface(_spec('settings', title: 'Settings'));
    expect(sid, 1);
    client.setAppPresence(AppPresence.accessory);
    expect(provider.presence, AppPresence.accessory);
    client.closeSurface(sid, true);
    expect(provider.surfaces, isEmpty);
  });

  test('AppSceneClient wire transport events: fan-out, pause/resume, cancel, malformed', () async {
    final tx = _WireAppSceneTransport();
    final client = AppSceneClient.transport(tx);
    expect(client.openSurface(_spec('wire')), 7);

    final lifeA = <SurfaceLifecycleKind>[];
    final lifeB = <SurfaceLifecycleKind>[];
    final presences = <AppPresence>[];

    final subA = client.surfaceLifecycle.listen((e) => lifeA.add(e.kind));
    final subB = client.surfaceLifecycle.listen((e) => lifeB.add(e.kind));
    final subP = client.presenceChanged.listen((e) => presences.add(e.presence));

    expect(tx.activeSubscribers, 3);
    subB.pause();

    tx.emitRaw(AppSceneDirectConstants.eventSurfaceLifecycle, Uint8List.fromList([0xFF]));
    tx.emitRaw(
      AppSceneDirectConstants.eventSurfaceLifecycle,
      const AppSceneSurfaceLifecycleEvent(surfaceId: 7, kind: SurfaceLifecycleKind.opened).encodeWire(),
    );
    tx.emitRaw(
      AppSceneDirectConstants.eventPresenceChanged,
      const AppScenePresenceChangedEvent(presence: AppPresence.adaptive).encodeWire(),
    );
    await Future<void>.delayed(Duration.zero);

    expect(lifeA, [SurfaceLifecycleKind.opened]);
    expect(lifeB, isEmpty);
    expect(presences, [AppPresence.adaptive]);

    await subA.cancel();
    subB.resume();
    await Future<void>.delayed(Duration.zero);
    expect(lifeB, [SurfaceLifecycleKind.opened]);

    await subB.cancel();
    await subP.cancel();
    expect(tx.activeSubscribers, 0);
    expect(tx.cancelCount, 3);
    await tx.closeAll();
  });

  test('AppSceneClient delivers events across live libnv_runtime router transport', () async {
    final libPath = Platform.environment['NV_RUNTIME_LIB'];
    if (libPath == null || libPath.isEmpty || !File(libPath).existsSync()) {
      markTestSkipped('NV_RUNTIME_LIB unset');
      return;
    }
    final api = RuntimeApi.open(libPath);
    final session = RuntimeSession(api);
    final transport = session.routerTransport();
    final client = AppSceneClient.transport(transport);
    try {
      final seen = <SurfaceLifecycleKind>[];
      final sub = client.surfaceLifecycle.listen((e) => seen.add(e.kind));
      session.pushHostEvent(
        AppSceneDirectConstants.serviceId,
        AppSceneDirectConstants.eventSurfaceLifecycle,
        const AppSceneSurfaceLifecycleEvent(surfaceId: 9, kind: SurfaceLifecycleKind.opened).encodeWire(),
      );
      await Future<void>.delayed(Duration.zero);
      expect(seen, [SurfaceLifecycleKind.opened]);
      await sub.cancel();

      var hits = 0;
      for (var i = 0; i < 40; i++) {
        final s = client.presenceChanged.listen((_) => hits += 1);
        session.pushHostEvent(
          AppSceneDirectConstants.serviceId,
          AppSceneDirectConstants.eventPresenceChanged,
          const AppScenePresenceChangedEvent(presence: AppPresence.standard).encodeWire(),
        );
        await Future<void>.delayed(Duration.zero);
        await s.cancel();
      }
      expect(hits, greaterThanOrEqualTo(40));
    } finally {
      transport.dispose();
      session.dispose();
    }
  });
}
