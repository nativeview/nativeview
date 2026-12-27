import * as _nv from '@nativeview/host';
import {
  SyncClient,
  SyncMethods,
  SyncRoomHandle,
  decodeSyncAnchorBiasWire,
  decodeSyncOpIdWire,
  decodeSyncTextAnchorWire,
  decodeSyncTextOpWire,
  decodeSyncValueWire,
  encodePeerPresenceWire,
  encodeRoomRefusalWire,
  encodeSetAsideTextWire,
  encodeSyncAnchorPositionWire,
  encodeSyncListItemWire,
  encodeSyncOpIdWire,
  encodeSyncPersonWire,
  encodeSyncTextAnchorWire,
  encodeSyncTextDeltaWire,
  encodeSyncTextMarkSpanWire,
  encodeSyncValueWire,
  type SyncDirectWasmExports,
  type SyncTextOp,
} from './sync_hybrid.generated.ts';

export * from './sync_hybrid.generated.ts';

export interface LoadedSyncModule {
  readonly client: SyncClient;
  readonly host: _nv.DirectWasmHost;
  dispose(): void;
}

/**
 * Loads the standalone `nativeview_sync.wasm` module against `@nativeview/host`'s shared
 * `DirectWasmHost` and optionally registers `SyncClient.SERVICE_ID` (both sync methods and
 * push events) on a shared `WasmServiceRouter`.
 */
export async function loadSyncWasm(
  source: _nv.WasmModuleSource,
  router?: _nv.WasmServiceRouter,
): Promise<LoadedSyncModule> {
  const host = new _nv.DirectWasmHost();
  let memory: WebAssembly.Memory | null = null;
  const imports: WebAssembly.Imports = {
    ...host.imports(),
    nv_sync: {
      nv_sync_getrandom: (ptr: number, len: number): number =>
        _nv.fillWasmRandom(memory, ptr, len),
    },
  };
  const instance = await _nv.instantiateWasmModule(source, imports);
  const exports = instance.exports as unknown as SyncDirectWasmExports;
  memory = exports.memory;
  const client = SyncClient.fromWasm(exports, host);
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
    unregister = router.register(SyncClient.SERVICE_ID, {
      invokeSync(methodId: number, request: Uint8Array): Uint8Array {
        switch (methodId) {
          case SyncMethods.createRoom: {
            const roomName = _nv.decodeRawStr(request);
            const h = client.createRoom(roomName);
            const w = new _nv.WireWriter();
            w.putU64(h.requireRawValue());
            return w.toBytes();
          }
          case SyncMethods.destroyRoom: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            r.requireEnd();
            client.destroyRoom(new SyncRoomHandle(raw));
            return new Uint8Array(0);
          }
          case SyncMethods.status: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            r.requireEnd();
            const out = client.status(new SyncRoomHandle(raw));
            const w = new _nv.WireWriter();
            w.putU32(out);
            return w.toBytes();
          }
          case SyncMethods.peerId: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            r.requireEnd();
            const out = client.peerId(new SyncRoomHandle(raw));
            const w = new _nv.WireWriter();
            w.putU64(out);
            return w.toBytes();
          }
          case SyncMethods.setAside: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            r.requireEnd();
            const list = client.setAside(new SyncRoomHandle(raw));
            const w = new _nv.WireWriter();
            w.putU32(list.length);
            for (const text of list) encodeSetAsideTextWire(w, text);
            return w.toBytes();
          }
          case SyncMethods.offerSetAside: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            r.requireEnd();
            return new Uint8Array([client.offerSetAside(new SyncRoomHandle(raw)) ? 1 : 0]);
          }
          case SyncMethods.dropSetAside: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            r.requireEnd();
            client.dropSetAside(new SyncRoomHandle(raw));
            return new Uint8Array(0);
          }
          case SyncMethods.refusal: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            r.requireEnd();
            const out = client.refusal(new SyncRoomHandle(raw));
            const w = new _nv.WireWriter();
            w.putU8(out === null ? 0 : 1);
            if (out !== null) encodeRoomRefusalWire(w, out);
            return w.toBytes();
          }
          case SyncMethods.access: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            r.requireEnd();
            const out = client.access(new SyncRoomHandle(raw));
            const w = new _nv.WireWriter();
            w.putU32(out);
            return w.toBytes();
          }
          case SyncMethods.person: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const peerId = r.readU64();
            r.requireEnd();
            const out = client.person(new SyncRoomHandle(raw), peerId);
            const w = new _nv.WireWriter();
            w.putU8(out === null ? 0 : 1);
            if (out !== null) encodeSyncPersonWire(w, out);
            return w.toBytes();
          }
          case SyncMethods.connect: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            r.requireEnd();
            client.connect(new SyncRoomHandle(raw));
            return new Uint8Array(0);
          }
          case SyncMethods.disconnect: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            r.requireEnd();
            client.disconnect(new SyncRoomHandle(raw));
            return new Uint8Array(0);
          }
          case SyncMethods.setLww: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const key = r.readStr();
            const value = decodeSyncValueWire(r);
            const nowMs = r.readU64();
            r.requireEnd();
            const op = client.setLww(new SyncRoomHandle(raw), key, value, nowMs);
            const w = new _nv.WireWriter();
            encodeSyncOpIdWire(w, op);
            return w.toBytes();
          }
          case SyncMethods.getLww: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const key = r.readStr();
            r.requireEnd();
            const val = client.getLww(new SyncRoomHandle(raw), key);
            const w = new _nv.WireWriter();
            if (val === null) {
              w.putU8(0);
            } else {
              w.putU8(1);
              encodeSyncValueWire(w, val);
            }
            return w.toBytes();
          }
          case SyncMethods.listPush: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const key = r.readStr();
            const value = decodeSyncValueWire(r);
            r.requireEnd();
            const op = client.listPush(new SyncRoomHandle(raw), key, value);
            const w = new _nv.WireWriter();
            encodeSyncOpIdWire(w, op);
            return w.toBytes();
          }
          case SyncMethods.listDelete: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const key = r.readStr();
            const target = decodeSyncOpIdWire(r);
            r.requireEnd();
            const op = client.listDelete(new SyncRoomHandle(raw), key, target);
            const w = new _nv.WireWriter();
            encodeSyncOpIdWire(w, op);
            return w.toBytes();
          }
          case SyncMethods.listRead: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const key = r.readStr();
            r.requireEnd();
            const items = client.listRead(new SyncRoomHandle(raw), key);
            const w = new _nv.WireWriter();
            w.putU32(items.length);
            for (const item of items) encodeSyncListItemWire(w, item);
            return w.toBytes();
          }
          case SyncMethods.counterIncrement: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const key = r.readStr();
            const delta = r.readU64();
            r.requireEnd();
            const op = client.counterIncrement(new SyncRoomHandle(raw), key, delta);
            const w = new _nv.WireWriter();
            encodeSyncOpIdWire(w, op);
            return w.toBytes();
          }
          case SyncMethods.counterDecrement: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const key = r.readStr();
            const delta = r.readU64();
            r.requireEnd();
            const op = client.counterDecrement(new SyncRoomHandle(raw), key, delta);
            const w = new _nv.WireWriter();
            encodeSyncOpIdWire(w, op);
            return w.toBytes();
          }
          case SyncMethods.counterValue: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const key = r.readStr();
            r.requireEnd();
            const total = client.counterValue(new SyncRoomHandle(raw), key);
            const w = new _nv.WireWriter();
            w.putI64(total);
            return w.toBytes();
          }
          case SyncMethods.textEdit: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const key = r.readStr();
            const count = r.readU32();
            if (count > _nv.MAX_WIRE_VEC_ITEMS) {
              throw new _nv.WireCodecError('lenOverflow', String(count));
            }
            const ops: SyncTextOp[] = [];
            for (let i = 0; i < count; i += 1) {
              ops.push(decodeSyncTextOpWire(r));
            }
            const join = r.readBool();
            const nowMs = r.readU64();
            r.requireEnd();
            const rev = client.textEdit(new SyncRoomHandle(raw), key, ops, join, nowMs);
            const w = new _nv.WireWriter();
            w.putU64(rev);
            return w.toBytes();
          }
          case SyncMethods.textRead: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const key = r.readStr();
            r.requireEnd();
            const text = client.textRead(new SyncRoomHandle(raw), key);
            return new TextEncoder().encode(text);
          }
          case SyncMethods.textMarks: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const key = r.readStr();
            const start = r.readU32();
            const end = r.readU32();
            r.requireEnd();
            const marks = client.textMarks(new SyncRoomHandle(raw), key, start, end);
            const w = new _nv.WireWriter();
            w.putU32(marks.length);
            for (const m of marks) encodeSyncTextMarkSpanWire(w, m);
            return w.toBytes();
          }
          case SyncMethods.textChangesSince: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const key = r.readStr();
            const sinceRev = r.readU64();
            r.requireEnd();
            const delta = client.textChangesSince(new SyncRoomHandle(raw), key, sinceRev);
            const w = new _nv.WireWriter();
            encodeSyncTextDeltaWire(w, delta);
            return w.toBytes();
          }
          case SyncMethods.textAnchor: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const key = r.readStr();
            const offset = r.readU32();
            const bias = decodeSyncAnchorBiasWire(r);
            r.requireEnd();
            const anchor = client.textAnchor(new SyncRoomHandle(raw), key, offset, bias);
            const w = new _nv.WireWriter();
            encodeSyncTextAnchorWire(w, anchor);
            return w.toBytes();
          }
          case SyncMethods.textResolveAnchor: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const key = r.readStr();
            const anchor = decodeSyncTextAnchorWire(r);
            r.requireEnd();
            const pos = client.textResolveAnchor(new SyncRoomHandle(raw), key, anchor);
            const w = new _nv.WireWriter();
            if (pos === null) {
              w.putBool(false);
            } else {
              w.putBool(true);
              encodeSyncAnchorPositionWire(w, pos);
            }
            return w.toBytes();
          }
          case SyncMethods.textUndo: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const nowMs = r.readU64();
            r.requireEnd();
            const acted = client.textUndo(new SyncRoomHandle(raw), nowMs);
            const w = new _nv.WireWriter();
            w.putBool(acted);
            return w.toBytes();
          }
          case SyncMethods.textRedo: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const nowMs = r.readU64();
            r.requireEnd();
            const acted = client.textRedo(new SyncRoomHandle(raw), nowMs);
            const w = new _nv.WireWriter();
            w.putBool(acted);
            return w.toBytes();
          }
          case SyncMethods.textCanUndo: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            r.requireEnd();
            const can = client.textCanUndo(new SyncRoomHandle(raw));
            const w = new _nv.WireWriter();
            w.putBool(can);
            return w.toBytes();
          }
          case SyncMethods.textCanRedo: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            r.requireEnd();
            const can = client.textCanRedo(new SyncRoomHandle(raw));
            const w = new _nv.WireWriter();
            w.putBool(can);
            return w.toBytes();
          }
          case SyncMethods.setCursor: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const x = r.readF32();
            const y = r.readF32();
            r.requireEnd();
            client.setCursor(new SyncRoomHandle(raw), x, y);
            return new Uint8Array(0);
          }
          case SyncMethods.setPresenceMeta: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const meta = r.readBytes();
            r.requireEnd();
            client.setPresenceMeta(new SyncRoomHandle(raw), meta);
            return new Uint8Array(0);
          }
          case SyncMethods.peers: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            r.requireEnd();
            const list = client.peers(new SyncRoomHandle(raw));
            const w = new _nv.WireWriter();
            w.putU32(list.length);
            for (const p of list) encodePeerPresenceWire(w, p);
            return w.toBytes();
          }
          case SyncMethods.exportSnapshot: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            r.requireEnd();
            return client.exportSnapshot(new SyncRoomHandle(raw));
          }
          case SyncMethods.ingestSyncFrame: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const bytes = r.readBytes();
            const nowMs = r.readU64();
            r.requireEnd();
            client.ingestSyncFrame(new SyncRoomHandle(raw), bytes, nowMs);
            return new Uint8Array(0);
          }
          case SyncMethods.ingestPresenceFrame: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const bytes = r.readBytes();
            const nowMs = r.readU64();
            r.requireEnd();
            const applied = client.ingestPresenceFrame(new SyncRoomHandle(raw), bytes, nowMs);
            const w = new _nv.WireWriter();
            w.putU32(applied);
            return w.toBytes();
          }
          case SyncMethods.popSyncOutbound: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            r.requireEnd();
            const out = client.popSyncOutbound(new SyncRoomHandle(raw));
            if (out === null) return new Uint8Array([0]);
            const reply = new Uint8Array(1 + out.byteLength);
            reply[0] = 1;
            reply.set(out, 1);
            return reply;
          }
          case SyncMethods.pollPresenceFrame: {
            const r = new _nv.WireReader(request);
            const raw = r.readU64();
            const nowMs = r.readU64();
            r.requireEnd();
            const out = client.pollPresenceFrame(new SyncRoomHandle(raw), nowMs);
            if (out === null) return new Uint8Array([0]);
            const reply = new Uint8Array(1 + out.byteLength);
            reply[0] = 1;
            reply.set(out, 1);
            return reply;
          }
          case SyncMethods.liveRoomCount: {
            const r = new _nv.WireReader(request);
            r.requireEnd();
            const count = client.liveRoomCount();
            const w = new _nv.WireWriter();
            w.putU32(count);
            return w.toBytes();
          }
          default:
            throw new _nv.DirectError(_nv.ModStatus.Unsupported, `unknown sync method ${methodId}`);
        }
      },
      events(signal?: AbortSignal) {
        return host.events(SyncClient.SERVICE_ID, signal);
      },
      dispose() {
        client.dispose();
      },
    });
  }

  return { client, host, dispose };
}
