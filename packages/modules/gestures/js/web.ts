import * as _nv from '@nativeview/host';
import {
  GestureArenaHandle,
  GesturesClient,
  GesturesMethods,
  decodeGestureCommandActionWire,
  decodeGestureSettingsWire,
  decodeGestureSpecNodeWire,
  decodePointerInputWire,
  decodePointerKindWire,
  decodeTrackpadInputWire,
  decodeTreePriorityWire,
  encodeFrameDemandWire,
  encodeGestureStepResultWire,
  type GesturesDirectWasmExports,
} from '../web/ts/gestures_hybrid.generated.ts';

export * from '../web/ts/gestures_hybrid.generated.ts';

export interface LoadedGesturesModule {
  readonly client: GesturesClient;
  readonly host: _nv.DirectWasmHost;
  dispose(): void;
}

function readArenaHandle(r: _nv.WireReader): GestureArenaHandle {
  const id = r.readU64();
  if (id === 0n) throw new _nv.WireCodecError('invalidHandle', 'zero GestureArenaHandle on wire');
  return new GestureArenaHandle(id);
}

/**
 * Loads the standalone `nativeview_gestures.wasm` module against `@nativeview/host`'s shared
 * `DirectWasmHost` and optionally registers `GesturesClient.SERVICE_ID` on a shared
 * `WasmServiceRouter`.
 */
export async function loadGesturesWasm(
  source: _nv.WasmModuleSource,
  router?: _nv.WasmServiceRouter,
): Promise<LoadedGesturesModule> {
  const host = new _nv.DirectWasmHost();
  const instance = await _nv.instantiateWasmModule(source, host.imports());
  const exports = instance.exports as unknown as GesturesDirectWasmExports;
  const client = GesturesClient.fromWasm(exports, host);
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
    unregister = router.register(GesturesClient.SERVICE_ID, {
      invokeSync(methodId: number, request: Uint8Array): Uint8Array {
        switch (methodId) {
          case GesturesMethods.createArena: {
            const r = new _nv.WireReader(request);
            const vw = r.readF32();
            const vh = r.readF32();
            r.requireEnd();
            const h = client.createArena(vw, vh);
            const w = new _nv.WireWriter();
            w.putU64(h.takeRawValue());
            return w.toBytes();
          }
          case GesturesMethods.destroyArena: {
            const r = new _nv.WireReader(request);
            const h = readArenaHandle(r);
            r.requireEnd();
            client.destroyArena(h);
            return new Uint8Array(0);
          }
          case GesturesMethods.liveArenaCount: {
            if (request.length !== 0) throw new _nv.DirectError(_nv.ModStatus.Codec, 'unexpected args');
            const w = new _nv.WireWriter();
            w.putU32(client.liveArenaCount());
            return w.toBytes();
          }
          case GesturesMethods.setViewport: {
            const r = new _nv.WireReader(request);
            const h = readArenaHandle(r);
            const width = r.readF32();
            const height = r.readF32();
            r.requireEnd();
            client.setViewport(h, width, height);
            return new Uint8Array(0);
          }
          case GesturesMethods.setSettings: {
            const r = new _nv.WireReader(request);
            const h = readArenaHandle(r);
            const settings = decodeGestureSettingsWire(r);
            r.requireEnd();
            client.setSettings(h, settings);
            return new Uint8Array(0);
          }
          case GesturesMethods.resetArena: {
            const r = new _nv.WireReader(request);
            const h = readArenaHandle(r);
            r.requireEnd();
            client.resetArena(h);
            return new Uint8Array(0);
          }
          case GesturesMethods.addTarget: {
            const r = new _nv.WireReader(request);
            const h = readArenaHandle(r);
            const parentTarget = r.readBool() ? r.readU32() : null;
            const priority = decodeTreePriorityWire(r);
            const spec = decodeGestureSpecNodeWire(r);
            r.requireEnd();
            const w = new _nv.WireWriter();
            w.putU32(client.addTarget(h, parentTarget, priority, spec));
            return w.toBytes();
          }
          case GesturesMethods.setTargetGestures: {
            const r = new _nv.WireReader(request);
            const h = readArenaHandle(r);
            const target = r.readU32();
            const priority = decodeTreePriorityWire(r);
            const spec = decodeGestureSpecNodeWire(r);
            r.requireEnd();
            client.setTargetGestures(h, target, priority, spec);
            return new Uint8Array(0);
          }
          case GesturesMethods.removeTarget: {
            const r = new _nv.WireReader(request);
            const h = readArenaHandle(r);
            const target = r.readU32();
            r.requireEnd();
            client.removeTarget(h, target);
            return new Uint8Array(0);
          }
          case GesturesMethods.onPointer: {
            const r = new _nv.WireReader(request);
            const h = readArenaHandle(r);
            const sample = decodePointerInputWire(r);
            r.requireEnd();
            const w = new _nv.WireWriter();
            encodeGestureStepResultWire(w, client.onPointer(h, sample));
            return w.toBytes();
          }
          case GesturesMethods.onTrackpad: {
            const r = new _nv.WireReader(request);
            const h = readArenaHandle(r);
            const sample = decodeTrackpadInputWire(r);
            r.requireEnd();
            const w = new _nv.WireWriter();
            encodeGestureStepResultWire(w, client.onTrackpad(h, sample));
            return w.toBytes();
          }
          case GesturesMethods.tick: {
            const r = new _nv.WireReader(request);
            const h = readArenaHandle(r);
            const nowMs = r.readU64();
            r.requireEnd();
            const w = new _nv.WireWriter();
            encodeGestureStepResultWire(w, client.tick(h, nowMs));
            return w.toBytes();
          }
          case GesturesMethods.sendCommand: {
            const r = new _nv.WireReader(request);
            const h = readArenaHandle(r);
            const target = r.readU32();
            const slot = r.readU32();
            const action = decodeGestureCommandActionWire(r);
            r.requireEnd();
            const w = new _nv.WireWriter();
            encodeGestureStepResultWire(w, client.sendCommand(h, target, slot, action));
            return w.toBytes();
          }
          case GesturesMethods.onHostTakeover: {
            const r = new _nv.WireReader(request);
            const h = readArenaHandle(r);
            const kind = decodePointerKindWire(r);
            const pointerId = r.readU32();
            r.requireEnd();
            client.onHostTakeover(h, kind, pointerId);
            return new Uint8Array(0);
          }
          case GesturesMethods.stateOf: {
            const r = new _nv.WireReader(request);
            const h = readArenaHandle(r);
            const target = r.readU32();
            const slot = r.readU32();
            r.requireEnd();
            const w = new _nv.WireWriter();
            w.putU32(client.stateOf(h, target, slot));
            return w.toBytes();
          }
          case GesturesMethods.demand: {
            const r = new _nv.WireReader(request);
            const h = readArenaHandle(r);
            const nowMs = r.readU64();
            r.requireEnd();
            const w = new _nv.WireWriter();
            encodeFrameDemandWire(w, client.demand(h, nowMs));
            return w.toBytes();
          }
          case GesturesMethods.isIdle: {
            const r = new _nv.WireReader(request);
            const h = readArenaHandle(r);
            r.requireEnd();
            const w = new _nv.WireWriter();
            w.putBool(client.isIdle(h));
            return w.toBytes();
          }
          default:
            throw new _nv.DirectError(_nv.ModStatus.Unsupported, `unknown gestures method ${methodId}`);
        }
      },
      dispose() {
        client.dispose();
      },
    });
  }

  return { client, host, dispose };
}

_nv.NvServiceRegistry.registerDefaultModuleLoader(GesturesClient.SERVICE_ID, () => {
  _nv.tryAutoLoadNativeModule('nativeview_gestures', {
    envVar: 'NV_GESTURES_DYLIB',
    moduleUrl: import.meta.url,
    reregisterSymbol: 'nv_mod_gestures_reregister_runtime',
    unregisterSymbol: 'nv_mod_gestures_unregister_runtime',
  });
});
