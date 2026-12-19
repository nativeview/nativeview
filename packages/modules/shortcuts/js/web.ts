import * as _nv from '@nativeview/host';
import {
  NamedShortcutKey,
  PhysicalKeyCode,
  PlatformKeyStyle,
  ShortcutsClient,
  ShortcutsMethods,
  decodePlatformKeyStyleWire,
  decodeShortcutInputWire,
  decodeShortcutSpecWire,
  encodeShortcutConflictWire,
  type ShortcutsDirectWasmExports,
} from '../web/ts/shortcuts_hybrid.generated.ts';

export * from '../web/ts/shortcuts_hybrid.generated.ts';

export interface LoadedShortcutsModule {
  readonly client: ShortcutsClient;
  readonly host: _nv.DirectWasmHost;
  dispose(): void;
}

/**
 * Loads the standalone `nativeview_shortcuts.wasm` module against `@nativeview/host`'s shared
 * `DirectWasmHost`, and optionally registers `ShortcutsClient.SERVICE_ID` on a shared
 * `WasmServiceRouter` so `ShortcutsClient.fromTransport(router)` and `ShortcutsClient.fromWasm(...)`
 * execute the exact same Rust `DirectShortcutsEngine`.
 */
export async function loadShortcutsWasm(
  source: _nv.WasmModuleSource,
  router: _nv.WasmServiceRouter | null = _nv.getDefaultWasmRouter(),
): Promise<LoadedShortcutsModule> {
  const host = new _nv.DirectWasmHost();
  const instance = await _nv.instantiateWasmModule(source, host.imports());
  const exports = instance.exports as unknown as ShortcutsDirectWasmExports;
  const client = ShortcutsClient.fromWasm(exports, host);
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
    unregister = router.register(ShortcutsClient.SERVICE_ID, {
      invokeSync(methodId: number, request: Uint8Array): Uint8Array {
        const w = new _nv.WireWriter();
        switch (methodId) {
          case ShortcutsMethods.pushScope: {
            const r = new _nv.WireReader(request);
            const priority = r.readI32();
            const active = r.readBool();
            const blocksLower = r.readBool();
            r.requireEnd();
            w.putU32(client.pushScope(priority, active, blocksLower));
            return w.toBytes();
          }
          case ShortcutsMethods.updateScope: {
            const r = new _nv.WireReader(request);
            const scopeId = r.readU32();
            const priority = r.readI32();
            const active = r.readBool();
            const blocksLower = r.readBool();
            r.requireEnd();
            w.putBool(client.updateScope(scopeId, priority, active, blocksLower));
            return w.toBytes();
          }
          case ShortcutsMethods.setScopeActive: {
            const r = new _nv.WireReader(request);
            const scopeId = r.readU32();
            const active = r.readBool();
            r.requireEnd();
            w.putBool(client.setScopeActive(scopeId, active));
            return w.toBytes();
          }
          case ShortcutsMethods.popScope: {
            const r = new _nv.WireReader(request);
            const scopeId = r.readU32();
            r.requireEnd();
            w.putBool(client.popScope(scopeId));
            return w.toBytes();
          }
          case ShortcutsMethods.register: {
            const r = new _nv.WireReader(request);
            const scopeId = r.readU32();
            const spec = decodeShortcutSpecWire(r);
            r.requireEnd();
            w.putU32(client.register(scopeId, spec));
            return w.toBytes();
          }
          case ShortcutsMethods.updateBinding: {
            const r = new _nv.WireReader(request);
            const bindingId = r.readU32();
            const spec = decodeShortcutSpecWire(r);
            r.requireEnd();
            w.putBool(client.updateBinding(bindingId, spec));
            return w.toBytes();
          }
          case ShortcutsMethods.unregister: {
            const r = new _nv.WireReader(request);
            const bindingId = r.readU32();
            r.requireEnd();
            w.putBool(client.unregister(bindingId));
            return w.toBytes();
          }
          case ShortcutsMethods.clear: {
            client.clear();
            return new Uint8Array(0);
          }
          case ShortcutsMethods.resolve: {
            const r = new _nv.WireReader(request);
            const input = decodeShortcutInputWire(r);
            const platform = decodePlatformKeyStyleWire(r);
            r.requireEnd();
            const out = client.resolve(input, platform);
            if (out === null) {
              w.putBool(false);
            } else {
              w.putBool(true);
              w.putU32(out);
            }
            return w.toBytes();
          }
          case ShortcutsMethods.formatHint: {
            const r = new _nv.WireReader(request);
            const spec = decodeShortcutSpecWire(r);
            const platform = decodePlatformKeyStyleWire(r);
            r.requireEnd();
            return new TextEncoder().encode(client.formatHint(spec, platform));
          }
          case ShortcutsMethods.validatePortable: {
            const r = new _nv.WireReader(request);
            const spec = decodeShortcutSpecWire(r);
            r.requireEnd();
            client.validatePortable(spec);
            return new Uint8Array(0);
          }
          case ShortcutsMethods.detectConflicts: {
            const list = client.detectConflicts();
            w.putU32(list.length);
            for (const c of list) encodeShortcutConflictWire(w, c);
            return w.toBytes();
          }
          case ShortcutsMethods.detectPlatformFromBrowser: {
            const r = new _nv.WireReader(request);
            const platform = r.readStr();
            const ua = r.readStr();
            r.requireEnd();
            w.putU32(client.detectPlatformFromBrowser(platform, ua));
            return w.toBytes();
          }
          case ShortcutsMethods.parsePhysicalCode: {
            const out = client.parsePhysicalCode(_nv.decodeUtf8Strict(request));
            if (out === null) {
              w.putBool(false);
            } else {
              w.putBool(true);
              w.putU32(out);
            }
            return w.toBytes();
          }
          case ShortcutsMethods.parseNamedKey: {
            const out = client.parseNamedKey(_nv.decodeUtf8Strict(request));
            if (out === null) {
              w.putBool(false);
            } else {
              w.putBool(true);
              w.putU32(out);
            }
            return w.toBytes();
          }
          default:
            throw new _nv.DirectError(_nv.ModStatus.Unsupported, `unknown shortcuts method ${methodId}`);
        }
      },
      dispose() {
        client.dispose();
      },
    });
  }

  return { client, host, dispose };
}

export { NamedShortcutKey, PhysicalKeyCode, PlatformKeyStyle };
