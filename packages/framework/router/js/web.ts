import * as _nv from '@nativeview/host';
import {
  RouterClient,
  RouterHandle,
  RouterMethods,
  decodeDeepLinkConfigWire,
  decodeGuardRuleWire,
  decodeNavPacketWire,
  decodeRoutePatternWire,
  encodeExtractedDeepLinkWire,
  encodeNavPacketWire,
  encodeNavigationCheckResultWire,
  encodeRouteSnapshotWire,
  type DeepLinkConfig,
  type GuardRule,
  type RoutePattern,
  type RouterDirectWasmExports,
} from './router_hybrid.generated.ts';

export * from './router_hybrid.generated.ts';

export interface LoadedRouterModule {
  readonly client: RouterClient;
  readonly host: _nv.DirectWasmHost;
  dispose(): void;
}

/**
 * Loads the standalone `nativeview_router.wasm` module against `@nativeview/host`'s shared
 * `DirectWasmHost` and optionally registers `RouterClient.SERVICE_ID` (methods + retained push
 * events) on a shared `WasmServiceRouter`.
 */
export async function loadRouterWasm(
  source: _nv.WasmModuleSource,
  router?: _nv.WasmServiceRouter,
): Promise<LoadedRouterModule> {
  const host = new _nv.DirectWasmHost();
  const instance = await _nv.instantiateWasmModule(source, host.imports());
  const exports = instance.exports as unknown as RouterDirectWasmExports;
  const client = RouterClient.fromWasm(exports, host);
  let unregister: (() => void) | null = null;
  let disposed = false;

  const dispose = (): void => {
    if (disposed) return;
    disposed = true;
    const unreg = unregister;
    unregister = null;
    if (unreg) {
      unreg();
    } else {
      client.dispose();
    }
  };

  if (router) {
    unregister = router.register(RouterClient.SERVICE_ID, {
      invokeSync(methodId: number, request: Uint8Array): Uint8Array {
        const r = new _nv.WireReader(request);
        const w = new _nv.WireWriter();
        switch (methodId) {
          case RouterMethods.createRouter: {
            const n = r.readU32();
            const patterns: RoutePattern[] = [];
            for (let i = 0; i < n; i += 1) patterns.push(decodeRoutePatternWire(r));
            const initialUri = r.readStr();
            r.requireEnd();
            const h = client.createRouter(patterns, initialUri);
            w.putU64(h.requireRawValue());
            return w.toBytes();
          }
          case RouterMethods.destroyRouter: {
            const id = r.readU64();
            r.requireEnd();
            client.destroyRouter(new RouterHandle(id));
            return new Uint8Array(0);
          }
          case RouterMethods.liveRouterCount: {
            r.requireEnd();
            w.putU32(client.liveRouterCount());
            return w.toBytes();
          }
          case RouterMethods.current: {
            const id = r.readU64();
            r.requireEnd();
            encodeRouteSnapshotWire(w, client.current(new RouterHandle(id)));
            return w.toBytes();
          }
          case RouterMethods.canGoBack: {
            const id = r.readU64();
            r.requireEnd();
            w.putBool(client.canGoBack(new RouterHandle(id)));
            return w.toBytes();
          }
          case RouterMethods.canGoForward: {
            const id = r.readU64();
            r.requireEnd();
            w.putBool(client.canGoForward(new RouterHandle(id)));
            return w.toBytes();
          }
          case RouterMethods.stackDepth: {
            const id = r.readU64();
            r.requireEnd();
            w.putU32(client.stackDepth(new RouterHandle(id)));
            return w.toBytes();
          }
          case RouterMethods.setGuardRules: {
            const id = r.readU64();
            const n = r.readU32();
            const rules: GuardRule[] = [];
            for (let i = 0; i < n; i += 1) rules.push(decodeGuardRuleWire(r));
            r.requireEnd();
            client.setGuardRules(new RouterHandle(id), rules);
            return new Uint8Array(0);
          }
          case RouterMethods.checkNavigation: {
            const id = r.readU64();
            const uri = r.readStr();
            r.requireEnd();
            encodeNavigationCheckResultWire(w, client.checkNavigation(new RouterHandle(id), uri));
            return w.toBytes();
          }
          case RouterMethods.push: {
            const id = r.readU64();
            const uri = r.readStr();
            r.requireEnd();
            encodeRouteSnapshotWire(w, client.push(new RouterHandle(id), uri));
            return w.toBytes();
          }
          case RouterMethods.replace: {
            const id = r.readU64();
            const uri = r.readStr();
            r.requireEnd();
            encodeRouteSnapshotWire(w, client.replace(new RouterHandle(id), uri));
            return w.toBytes();
          }
          case RouterMethods.pop: {
            const id = r.readU64();
            r.requireEnd();
            encodeRouteSnapshotWire(w, client.pop(new RouterHandle(id)));
            return w.toBytes();
          }
          case RouterMethods.popToRoot: {
            const id = r.readU64();
            r.requireEnd();
            encodeRouteSnapshotWire(w, client.popToRoot(new RouterHandle(id)));
            return w.toBytes();
          }
          case RouterMethods.go: {
            const id = r.readU64();
            const delta = r.readI32();
            r.requireEnd();
            encodeRouteSnapshotWire(w, client.go(new RouterHandle(id), delta));
            return w.toBytes();
          }
          case RouterMethods.openModal: {
            const id = r.readU64();
            const uri = r.readStr();
            r.requireEnd();
            encodeRouteSnapshotWire(w, client.openModal(new RouterHandle(id), uri));
            return w.toBytes();
          }
          case RouterMethods.dismissModal: {
            const id = r.readU64();
            r.requireEnd();
            encodeRouteSnapshotWire(w, client.dismissModal(new RouterHandle(id)));
            return w.toBytes();
          }
          case RouterMethods.applyDeepLink: {
            const id = r.readU64();
            const cfg: DeepLinkConfig = decodeDeepLinkConfigWire(r);
            const rawUri = r.readStr();
            r.requireEnd();
            encodeRouteSnapshotWire(w, client.applyDeepLink(new RouterHandle(id), cfg, rawUri));
            return w.toBytes();
          }
          case RouterMethods.extractDeepLink: {
            const cfg: DeepLinkConfig = decodeDeepLinkConfigWire(r);
            const rawUri = r.readStr();
            r.requireEnd();
            encodeExtractedDeepLinkWire(w, client.extractDeepLink(cfg, rawUri));
            return w.toBytes();
          }
          case RouterMethods.encodeNavPacket: {
            const pkt = decodeNavPacketWire(r);
            r.requireEnd();
            return client.encodeNavPacket(pkt);
          }
          case RouterMethods.decodeNavPacket: {
            encodeNavPacketWire(w, client.decodeNavPacket(request));
            return w.toBytes();
          }
          default:
            throw new _nv.DirectError(_nv.ModStatus.Unsupported, `unknown router method ${methodId}`);
        }
      },
      events(signal?: AbortSignal) {
        return host.events(RouterClient.SERVICE_ID, signal);
      },
      dispose() {
        client.dispose();
      },
    });
  }

  return { client, host, dispose };
}
