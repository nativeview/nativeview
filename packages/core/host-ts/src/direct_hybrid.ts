/**
 * Direct-First Hybrid FFI TypeScript/WASM runtime prelude (`ModStatus`, `DirectError`,
 * `DirectWasmSinkTable`, `DirectByteTransport`, `DirectEventBus`, and strict codec/slice helpers).
 */
import { Key64 } from './key64.ts';
import { UTF8_DECODER, requireWellFormed } from './utf8.ts';
import { WireCodecError } from './wire_codec.ts';

const UTF8_ENCODER = new TextEncoder();

export const MAX_WIRE_VEC_ITEMS = 65536 as const;

export const ModStatus = {
  Ok: 0,
  OkNone: 1,
  ErrMessage: -1,
  Unsupported: -2,
  PermissionDenied: -3,
  InvalidArg: -4,
  NotFound: -5,
  Cancelled: -6,
  IoError: -7,
  InternalError: -8,
  SchemaMismatch: -9,
  NullHandle: -10,
  Codec: -11,
} as const;
export type ModStatus = (typeof ModStatus)[keyof typeof ModStatus];

export function isValidModStatus(raw: number): raw is ModStatus {
  return Number.isInteger(raw) && raw >= ModStatus.Codec && raw <= ModStatus.OkNone;
}

export function decodeModStatus(raw: number): ModStatus {
  if (!isValidModStatus(raw)) {
    throw new WireCodecError('invalidEnum', `invalid ModStatus discriminant ${raw}`);
  }
  return raw;
}

export function checkedUsize(v: bigint): number {
  if (v < 0n || v > BigInt(Number.MAX_SAFE_INTEGER)) {
    throw new WireCodecError('lenOverflow', `usize ${v} exceeds Number.MAX_SAFE_INTEGER`);
  }
  return Number(v);
}

export function checkedWasmUsizeArg(v: number): number {
  if (!Number.isSafeInteger(v) || v < 0 || v > 0xffff_ffff) {
    throw new DirectError(ModStatus.InvalidArg, `usize argument out of wasm32 range: ${v}`);
  }
  return v >>> 0;
}

export function encodeUtf8Strict(s: string): Uint8Array {
  requireWellFormed(s);
  return UTF8_ENCODER.encode(s);
}

export function decodeUtf8Strict(bytes: Uint8Array): string {
  try {
    return UTF8_DECODER.decode(bytes);
  } catch {
    throw new DirectError(ModStatus.Codec, `invalid UTF-8 (${bytes.byteLength} bytes)`);
  }
}

export function decodeBoolAbi(raw: number): boolean {
  if (raw === 0) return false;
  if (raw === 1) return true;
  throw new DirectError(ModStatus.Codec, `invalid ABI bool byte ${raw}`);
}

export function checkedWasmSlice(memory: WebAssembly.Memory, rawPtr: number, rawLen: number): Uint8Array<ArrayBuffer> {
  const ptr = rawPtr >>> 0;
  const len = rawLen >>> 0;
  if (len === 0) {
    return new Uint8Array(0);
  }
  if (ptr === 0 || ptr + len > memory.buffer.byteLength) {
    throw new DirectError(ModStatus.Codec, `invalid WASM slice ptr=${ptr} len=${len}`);
  }
  return new Uint8Array(memory.buffer, ptr, len).slice();
}

export class DirectError extends Error {
  readonly code: number;

  constructor(code: number, detail: string) {
    super(detail);
    this.name = 'DirectError';
    this.code = code;
  }

  static checkSchema(expected: Key64, actual: Key64): void {
    if (!expected.equals(actual)) {
      throw new DirectError(ModStatus.SchemaMismatch, `expected ${expected}, got ${actual}`);
    }
  }
}

export type WasmSyncSinkFn = (ptr: number, len: number) => void;
export type WasmAsyncDoneFn = (requestId: bigint, status: number, ptr: number, len: number) => void;

/**
 * Callback table bridging real `wasm32` `"nve_direct"` imported trampolines (`nve_wasm_bytes_sink`
 * and `nve_wasm_async_done`) to generated `<Pascal>DirectWasmClient` calls via integer `u32` IDs.
 */
export class DirectWasmSinkTable {
  private nextId = 1;
  private readonly syncSinks = new Map<number, WasmSyncSinkFn>();
  private readonly asyncSinks = new Map<number, WasmAsyncDoneFn>();

  get liveCount(): number {
    return this.syncSinks.size + this.asyncSinks.size;
  }

  private allocId(): number {
    for (let i = 0; i < 65536; i += 1) {
      const id = this.nextId;
      this.nextId = id >= 0x7fff_ffff ? 1 : id + 1;
      if (!this.syncSinks.has(id) && !this.asyncSinks.has(id)) {
        return id;
      }
    }
    throw new DirectError(ModStatus.InternalError, 'DirectWasmSinkTable exhausted');
  }

  imports(): {
    nve_direct: {
      nve_wasm_bytes_sink: (cbId: number, ptr: number, len: number) => void;
      nve_wasm_async_done: (cbId: number, requestId: bigint, status: number, ptr: number, len: number) => void;
    };
  } {
    return {
      nve_direct: {
        nve_wasm_bytes_sink: (cbId: number, ptr: number, len: number): void => {
          const fn = this.syncSinks.get(cbId >>> 0);
          if (fn !== void 0) {
            fn(ptr >>> 0, len >>> 0);
          }
        },
        nve_wasm_async_done: (cbId: number, requestId: bigint, status: number, ptr: number, len: number): void => {
          const id = cbId >>> 0;
          const fn = this.asyncSinks.get(id);
          if (fn !== void 0) {
            this.asyncSinks.delete(id);
            fn(requestId, status | 0, ptr >>> 0, len >>> 0);
          }
        },
      },
    };
  }

  registerSyncSink(fn: WasmSyncSinkFn): number {
    const id = this.allocId();
    this.syncSinks.set(id, fn);
    return id;
  }

  removeSyncSink(id: number): void {
    this.syncSinks.delete(id >>> 0);
  }

  registerAsyncSink(fn: WasmAsyncDoneFn): number {
    const id = this.allocId();
    this.asyncSinks.set(id, fn);
    return id;
  }

  removeAsyncSink(id: number): void {
    this.asyncSinks.delete(id >>> 0);
  }
}

export interface DirectByteTransport {
  callSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array;
  callAsync?(serviceId: number, methodId: number, request: Uint8Array): Promise<Uint8Array>;
}

export type DirectEventListener = (
  serviceId: number,
  eventId: number,
  retained: boolean,
  payload: Uint8Array,
) => void;

/** In-memory Direct-First event bus with retained snapshot replay for web/WASM hosts. */
export class DirectEventBus {
  private readonly listeners = new Set<DirectEventListener>();
  private readonly retained = new Map<string, { serviceId: number; eventId: number; payload: Uint8Array }>();

  publish(serviceId: number, eventId: number, retained: boolean, payload: Uint8Array): void {
    const copy = payload.slice();
    if (retained) {
      this.retained.set(`${serviceId}:${eventId}`, { serviceId, eventId, payload: copy });
    }
    for (const listener of this.listeners) {
      listener(serviceId, eventId, retained, copy);
    }
  }

  subscribe(listener: DirectEventListener, replayRetained = true): () => void {
    this.listeners.add(listener);
    if (replayRetained) {
      for (const snap of this.retained.values()) {
        listener(snap.serviceId, snap.eventId, true, snap.payload.slice());
      }
    }
    return () => {
      this.listeners.delete(listener);
    };
  }
}
