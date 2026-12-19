import {
  ModStatus,
  NvLocalEventHub,
  NvServiceRegistry,
  WireWriter,
  createHybridHostRuntime,
} from '@nativeview/host';
import {
  AppSceneClient,
  AppSceneEvents,
  encodeDisplayInfoWire,
  encodeSurfaceBoundsUpdateWire,
  type AppSceneProvider,
} from '../web/ts/app_scene_hybrid.generated.ts';
import { createAppSceneHost } from '../web/js/host.js';

export * from '../web/ts/app_scene_hybrid.generated.ts';
/** The browser `AppSceneProvider` the Rust web leaf installs; JS embedders can install it too. */
export { createAppSceneHost } from '../web/js/host.js';

const RETAINED_EVENT_FLAG = 1;

type DefaultAppScene = { host: AppSceneProvider; hub: NvLocalEventHub };
let _defaultAppScene: DefaultAppScene | null = null;

function ensureDefaultAppScene(): DefaultAppScene {
  if (!_defaultAppScene) {
    const hub = new NvLocalEventHub();
    const host = createAppSceneHost(
      {
        surfaceLifecycle(surfaceId, kind) {
          const w = new WireWriter();
          w.putU32(surfaceId);
          w.putU8(kind);
          hub.emit(AppSceneClient.SERVICE_ID, AppSceneEvents.surfaceLifecycle, 0, w.toBytes());
          return ModStatus.Ok;
        },
        surfaceBoundsChanged(update) {
          const w = new WireWriter();
          encodeSurfaceBoundsUpdateWire(w, update);
          hub.emit(AppSceneClient.SERVICE_ID, AppSceneEvents.surfaceBoundsChanged, 0, w.toBytes());
          return ModStatus.Ok;
        },
        surfaceStateChanged(surfaceId, state) {
          const w = new WireWriter();
          w.putU32(surfaceId);
          w.putU8(state);
          hub.emit(AppSceneClient.SERVICE_ID, AppSceneEvents.surfaceStateChanged, 0, w.toBytes());
          return ModStatus.Ok;
        },
        displaysChanged(displays) {
          const w = new WireWriter();
          w.putU32(displays.length);
          for (const d of displays) encodeDisplayInfoWire(w, d);
          hub.emit(
            AppSceneClient.SERVICE_ID,
            AppSceneEvents.displaysChanged,
            RETAINED_EVENT_FLAG,
            w.toBytes(),
          );
          return ModStatus.Ok;
        },
        presenceChanged(presence) {
          const w = new WireWriter();
          w.putU8(presence);
          hub.emit(
            AppSceneClient.SERVICE_ID,
            AppSceneEvents.presenceChanged,
            RETAINED_EVENT_FLAG,
            w.toBytes(),
          );
          return ModStatus.Ok;
        },
      },
      createHybridHostRuntime(),
    );
    _defaultAppScene = { host, hub };
  }
  return _defaultAppScene;
}

NvServiceRegistry.registerDefaultProviderFactory(
  AppSceneClient.SERVICE_ID,
  () => ensureDefaultAppScene().host,
);
NvServiceRegistry.registerDefaultEventTransportFactory(
  AppSceneClient.SERVICE_ID,
  () => ensureDefaultAppScene().hub,
);
