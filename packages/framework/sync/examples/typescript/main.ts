import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  SyncClient,
  SyncMethods,
  decodeSyncValueWire,
  encodeSyncOpIdWire,
  encodeSyncValueWire,
  type SyncValue,
} from '../../js/index.ts';

/**
 * Minimal local wire transport for standalone example execution.
 * In web/WASM apps, call `await loadSyncWasm(wasmBytes)` to run the compiled Rust module.
 */
class LocalSyncTransport implements NvServiceTransport {
  private nextRoom = 0n;
  private seq = 0n;
  private readonly values = new Map<string, SyncValue>();
  private readonly counters = new Map<string, bigint>();

  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== SyncClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    const r = new _nv.WireReader(request);
    const w = new _nv.WireWriter();
    switch (methodId) {
      case SyncMethods.createRoom: {
        if (_nv.decodeRawStr(request).length === 0) {
          throw new _nv.DirectError(_nv.ModStatus.InvalidArg, 'room name must not be empty');
        }
        this.nextRoom += 1n;
        w.putU64(this.nextRoom);
        return w.toBytes();
      }
      case SyncMethods.destroyRoom: {
        r.readU64();
        return new Uint8Array(0);
      }
      case SyncMethods.setLww: {
        r.readU64();
        const key = r.readStr();
        const value = decodeSyncValueWire(r);
        r.readU64();
        this.values.set(key, value);
        this.seq += 1n;
        encodeSyncOpIdWire(w, { peerId: 1n, seq: this.seq });
        return w.toBytes();
      }
      case SyncMethods.getLww: {
        r.readU64();
        const key = r.readStr();
        const val = this.values.get(key);
        if (val === undefined) {
          w.putU8(0);
        } else {
          w.putU8(1);
          encodeSyncValueWire(w, val);
        }
        return w.toBytes();
      }
      case SyncMethods.counterIncrement: {
        r.readU64();
        const key = r.readStr();
        const delta = r.readU64();
        this.counters.set(key, (this.counters.get(key) ?? 0n) + delta);
        this.seq += 1n;
        encodeSyncOpIdWire(w, { peerId: 1n, seq: this.seq });
        return w.toBytes();
      }
      case SyncMethods.counterValue: {
        r.readU64();
        const key = r.readStr();
        w.putI64(this.counters.get(key) ?? 0n);
        return w.toBytes();
      }
      default:
        throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown method');
    }
  }

  async invokeAsync(serviceId: number, methodId: number, request: Uint8Array): Promise<Uint8Array> {
    return this.invokeSync(serviceId, methodId, request);
  }

  async *events(_serviceId: number): AsyncIterable<NvRawHostEvent> {}
}

function main(): void {
  _nv.NvServiceRegistry.setDefaultTransport(new LocalSyncTransport());

  // #region quickstart
  const sync = new SyncClient();
  const room = sync.createRoom('design-review');
  try {
    sync.setLww(room, 'doc.title', { tag: 'Text', value: 'Launch Plan' }, 1_000n);
    const title = sync.getLww(room, 'doc.title');
    if (!title || title.tag !== 'Text' || title.value !== 'Launch Plan') {
      throw new Error('expected Launch Plan');
    }

    sync.counterIncrement(room, 'votes', 3n);
    if (sync.counterValue(room, 'votes') !== 3n) {
      throw new Error('expected 3 votes');
    }
  } finally {
    room.close();
  }
  // #endregion quickstart

  try {
    sync.createRoom('').close();
    throw new Error('expected InvalidArg for an empty room name');
  } catch (error) {
    if (!(error instanceof _nv.DirectError) || error.code !== _nv.ModStatus.InvalidArg) throw error;
  }

  console.log('TypeScript SyncClient example passed');
}

main();
