import { NvServiceRegistry } from '@nativeview/host';
import {
  AppSceneClient,
  DismissPolicy,
  FlyoutAnchorKind,
  FlyoutChrome,
  FlyoutEdge,
  FlyoutSizing,
  SurfaceMaterial,
  SurfaceRole,
  type AppPresence,
  type AppProgress,
  type AppSceneCapabilities,
  type AppSceneProvider,
  type DisplayInfo,
  type FlyoutReanchorSpec,
  type SceneState,
  type ScreenRect,
  type SurfaceOpenSpec,
} from '../../js/index.ts';

class DemoAppSceneProvider implements AppSceneProvider {
  private nextId = 1;
  readonly surfaces = new Map<number, SurfaceOpenSpec>();

  capabilities(): AppSceneCapabilities {
    return {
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
    };
  }
  setAppPresence(_p: AppPresence): void {}
  setAppBadge(_label: string | null): void {}
  setAppProgress(_progress: AppProgress): void {}
  requestAppQuit(): void {}
  openSurface(spec: SurfaceOpenSpec): number {
    const id = this.nextId++;
    this.surfaces.set(id, spec);
    return id;
  }
  toggleSurface(spec: SurfaceOpenSpec): number | null { return this.openSurface(spec); }
  closeSurface(surfaceId: number, _force: boolean): void { this.surfaces.delete(surfaceId); }
  focusSurface(_surfaceId: number): void {}
  setSurfaceTitle(_surfaceId: number, _title: string): void {}
  setSurfaceBounds(_surfaceId: number, _bounds: ScreenRect): void {}
  setSurfaceState(_surfaceId: number, _state: SceneState): void {}
  reanchorFlyout(_spec: FlyoutReanchorSpec): void {}
  respondCloseRequest(_surfaceId: number, _allow: boolean): void {}
  listDisplays(): DisplayInfo[] { return []; }
}

const provider = new DemoAppSceneProvider();
NvServiceRegistry.registerProvider(AppSceneClient.SERVICE_ID, provider);

try {
  // #region quickstart
  const scene = new AppSceneClient();

  const caps = scene.capabilities();
  if (!caps.supportsMultiSurface) throw new Error('multi-surface unsupported');

  const sid = scene.openSurface({
    surfaceKey: 'settings',
    singleton: true,
    role: SurfaceRole.Secondary,
    title: 'Settings',
    initialProps: new Uint8Array(0),
    initialBounds: { x: 120, y: 80, width: 640, height: 480 },
    minSize: null,
    maxSize: null,
    flags: 0x3,
    parentSurfaceId: 0,
    anchorKind: FlyoutAnchorKind.None,
    anchorId: 0,
    anchorRect: null,
    preferredEdge: FlyoutEdge.Auto,
    chrome: FlyoutChrome.FloatingPanel,
    sizing: FlyoutSizing.Fixed,
    dismiss: DismissPolicy.Manual,
    material: SurfaceMaterial.Opaque,
    hibernateOnDismiss: false,
    followActiveSpace: false,
  });
  scene.setSurfaceTitle(sid, 'Preferences');
  scene.closeSurface(sid, true);
  // #endregion quickstart

  if (provider.surfaces.size !== 0) throw new Error('expected surfaces closed');
  console.log(`TypeScript AppSceneClient example passed: sid=${sid}`);
} finally {
  NvServiceRegistry.clear();
}
