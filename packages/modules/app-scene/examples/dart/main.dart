import 'dart:typed_data';

import 'package:nativeview_app_scene_dart/web.dart';
import 'package:nativeview_host/nativeview_host.dart';

final class _DemoAppSceneProvider implements AppSceneLocalProvider {
  int _nextId = 1;
  final Map<int, SurfaceOpenSpec> surfaces = {};

  @override
  AppSceneCapabilities capabilities() => const AppSceneCapabilities(
        supportsMultiSurface: true,
        supportsAccessoryMode: false,
        supportsAnchoredFlyout: false,
        supportsStatusItemAnchor: false,
        supportsGlobalPositioning: false,
        supportsSheet: false,
        supportsPip: false,
        supportsBackdropMaterial: false,
        supportsAppBadge: false,
        reserved0: 0,
        reserved1: 0,
        reserved2: 0,
      );
  @override
  void setAppPresence(AppPresence presence) {}
  @override
  void setAppBadge(String? label) {}
  @override
  void setAppProgress(AppProgress progress) {}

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
  List<DisplayInfo> listDisplays() => const [];
}

void main() {
  final provider = _DemoAppSceneProvider();
  NvServiceRegistry.registerProvider(AppSceneDirectConstants.serviceId, provider);
  try {
    // #region quickstart
    final scene = AppSceneClient();

    final caps = scene.capabilities();
    if (!caps.supportsMultiSurface) return;

    final spec = SurfaceOpenSpec(
      surfaceKey: 'settings',
      singleton: true,
      role: SurfaceRole.secondary,
      title: 'Settings',
      initialProps: Uint8List(0),
      initialBounds: const ScreenRect(x: 120, y: 80, width: 640, height: 480),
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
    final sid = scene.openSurface(spec);
    scene.setSurfaceTitle(sid, 'Preferences');
    scene.closeSurface(sid, true);
    // #endregion quickstart

    if (provider.surfaces.isNotEmpty) {
      throw StateError('expected surfaces closed');
    }
    print('Dart AppSceneClient example passed: sid=$sid');
  } finally {
    NvServiceRegistry.clear();
  }
}
