/**
 * `NvServiceTransport` backed by a live `NvRuntimeApi` host router bridge (`invoke_host_service`,
 * `cancel_host_request`, `set_host_event_callback`) for Node/Electron/WASM embedders.
 */
import { EMPTY_BYTES } from '../codec/wire.ts';
import type { Key64 } from '../codec/key64.ts';
import {
  NV_DIRECT_EVENT_FLAG_RETAINED,
  NV_HOST_METHOD_VERIFY_SCHEMA,
  NV_HOST_STATUS,
} from '../generated/nv_abi.generated.ts';
import { DirectError, ModStatus } from './direct_hybrid.ts';
import type { DirectCallOptions } from './direct_wasm.ts';
import { NvEventChannel, type NvRawHostEvent, type NvServiceTransport } from './service_transport.ts';

const NV_HOST_OK = NV_HOST_STATUS.OK;
const NV_HOST_PENDING = NV_HOST_STATUS.PENDING;
const NV_HOST_BUFFER_TOO_SMALL = NV_HOST_STATUS.BUFFER_TOO_SMALL;
const NV_HOST_SCHEMA_MISMATCH = NV_HOST_STATUS.SCHEMA_MISMATCH;
const MAX_BUFFER_RETRIES = 3;
const _utf8Encoder = new TextEncoder();
const _utf8Decoder = new TextDecoder();

export interface NvRouterInvokeResult {
  readonly status: number;
  readonly payload?: Uint8Array;
  readonly needed?: number;
  readonly requestId?: bigint;
}

export type NvRouterCompleteFn = (requestId: bigint, status: number, payload: Uint8Array) => void;
export type NvRouterEventFn = (
  serviceId: number,
  eventId: number,
  flags: number,
  payload: Uint8Array,
) => void;

/** Low-level binding to `libnv_runtime`'s host-side router functions (WASM or native addon). */
export interface NvRuntimeRouterBridge {
  /**
   * Optional zero-wrapper-object synchronous fast path (used by the Node-API addon).
   * Throws an error with numeric `nvHostStatus` on non-OK `NvHostStatus`.
   */
  invokeSyncFast?(
    ownerTag: bigint,
    serviceId: number,
    methodId: number,
    request: Uint8Array,
  ): Uint8Array;
  invokeHostService(
    ownerTag: bigint,
    serviceId: number,
    methodId: number,
    request: Uint8Array,
    outCap: number,
    onComplete?: NvRouterCompleteFn,
  ): NvRouterInvokeResult;
  cancelHostRequest(ownerTag: bigint, requestId: bigint): number;
  setHostEventCallback(cb: NvRouterEventFn | null): number;
}

let _nextTsOwnerTag = 1n;

function allocTsOwnerTag(): bigint {
  const tag = _nextTsOwnerTag;
  _nextTsOwnerTag = tag >= 0xffff_ffffn ? 1n : tag + 1n;
  return tag;
}

function mapHostError(rc: number): number {
  if (rc === NV_HOST_BUFFER_TOO_SMALL || rc >= 0) {
    return ModStatus.InternalError;
  }
  return rc;
}

/**
 * Production `NvServiceTransport` routing calls through `NvRuntimeRouterBridge` with bounded
 * `BufferTooSmall` retry, `AbortSignal` cancellation, `ownerTag` isolation, and event streaming.
 */
export class RuntimeRouterTransport implements NvServiceTransport {
  private readonly bridge: NvRuntimeRouterBridge;
  readonly ownerTag: bigint;
  private readonly channels = new Map<number, Set<NvEventChannel<NvRawHostEvent>>>();
  private readonly retained = new Map<number, Map<number, NvRawHostEvent>>();
  private readonly pendingRejects = new Set<(err: DirectError) => void>();
  private readonly verifiedSchemas = new Map<number, Key64>();
  private eventInstalled = false;
  private closed = false;

  constructor(bridge: NvRuntimeRouterBridge, ownerTag: bigint = allocTsOwnerTag()) {
    this.bridge = bridge;
    this.ownerTag = ownerTag;
  }

  private retryBufferTooSmall(
    serviceId: number,
    methodId: number,
    request: Uint8Array,
    initialNeed: number,
  ): Uint8Array {
    let need = initialNeed;
    for (let attempt = 0; attempt < MAX_BUFFER_RETRIES; attempt += 1) {
      if (!Number.isSafeInteger(need) || need <= 0) {
        throw new DirectError(ModStatus.InternalError, `invalid reply size: ${need}`);
      }
      const res = this.bridge.invokeHostService(this.ownerTag, serviceId, methodId, request, need);
      if (res.status === NV_HOST_OK) {
        return res.payload ?? EMPTY_BYTES;
      }
      if (res.status !== NV_HOST_BUFFER_TOO_SMALL) {
        throw new DirectError(mapHostError(res.status), `invokeHostService retry failed: ${res.status}`);
      }
      need = res.needed ?? 0;
    }
    throw new DirectError(ModStatus.InternalError, 'invokeHostService exceeded buffer resize retries');
  }

  verifySchema(serviceId: number, schemaHash: Key64, serviceName: string): void {
    if (this.closed) return;
    const prev = this.verifiedSchemas.get(serviceId);
    if (prev !== undefined && (prev === schemaHash || prev.equals(schemaHash))) return;
    const nameBytes = _utf8Encoder.encode(serviceName);
    const req = new Uint8Array(8 + nameBytes.length);
    const dv = new DataView(req.buffer);
    dv.setUint32(0, schemaHash.lo, true);
    dv.setUint32(4, schemaHash.hi, true);
    req.set(nameBytes, 8);
    const res = this.bridge.invokeHostService(
      this.ownerTag,
      serviceId,
      NV_HOST_METHOD_VERIFY_SCHEMA,
      req,
      1024,
    );
    if (res.status === NV_HOST_SCHEMA_MISMATCH) {
      const msg =
        res.payload && res.payload.length > 0
          ? _utf8Decoder.decode(res.payload)
          : `service schema mismatch: ${res.status}`;
      throw new DirectError(ModStatus.SchemaMismatch, msg);
    }
    if (res.status === NV_HOST_OK) {
      this.verifiedSchemas.set(serviceId, schemaHash);
    }
  }

  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (this.closed) {
      throw new DirectError(ModStatus.Cancelled, 'transport closed');
    }
    if (this.bridge.invokeSyncFast) {
      try {
        return this.bridge.invokeSyncFast(this.ownerTag, serviceId, methodId, request);
      } catch (err) {
        if (err instanceof DirectError) throw err;
        const raw = (err as { nvHostStatus?: unknown } | null)?.nvHostStatus;
        if (typeof raw === 'number') {
          const msg = err instanceof Error ? err.message : `invokeHostService failed: ${raw}`;
          if (raw === NV_HOST_SCHEMA_MISMATCH) {
            throw new DirectError(ModStatus.SchemaMismatch, msg);
          }
          throw new DirectError(mapHostError(raw), msg);
        }
        throw new DirectError(ModStatus.InternalError, err instanceof Error ? err.message : String(err));
      }
    }
    const res = this.bridge.invokeHostService(this.ownerTag, serviceId, methodId, request, 4096);
    if (res.status === NV_HOST_OK) {
      return res.payload ?? EMPTY_BYTES;
    }
    if (res.status === NV_HOST_BUFFER_TOO_SMALL) {
      return this.retryBufferTooSmall(serviceId, methodId, request, res.needed ?? 0);
    }
    if (res.status === NV_HOST_SCHEMA_MISMATCH && res.payload && res.payload.length > 0) {
      throw new DirectError(ModStatus.SchemaMismatch, _utf8Decoder.decode(res.payload));
    }
    throw new DirectError(mapHostError(res.status), `invokeHostService failed: ${res.status}`);
  }

  invokeAsync(
    serviceId: number,
    methodId: number,
    request: Uint8Array,
    options?: DirectCallOptions,
  ): Promise<Uint8Array> {
    if (this.closed || options?.signal?.aborted) {
      return Promise.reject(new DirectError(ModStatus.Cancelled, 'cancelled'));
    }
    return new Promise<Uint8Array>((resolve, reject) => {
      let settled = false;
      let pendingReqId = 0n;
      const signal = options?.signal;
      const onAbort = (): void => {
        if (!settled && pendingReqId !== 0n && !this.closed) {
          this.bridge.cancelHostRequest(this.ownerTag, pendingReqId);
        }
      };
      const rejectOnDispose = (err: DirectError): void => finish(err);
      const finish = (err: DirectError | null, payload?: Uint8Array): void => {
        if (settled) return;
        settled = true;
        this.pendingRejects.delete(rejectOnDispose);
        signal?.removeEventListener('abort', onAbort);
        if (err) reject(err);
        else resolve(payload ?? EMPTY_BYTES);
      };
      this.pendingRejects.add(rejectOnDispose);
      const res = this.bridge.invokeHostService(
        this.ownerTag,
        serviceId,
        methodId,
        request,
        4096,
        (_reqId, status, payload) => {
          if (status === NV_HOST_OK) finish(null, payload);
          else finish(new DirectError(mapHostError(status), `host async call failed: ${status}`));
        },
      );
      if (res.status === NV_HOST_PENDING) {
        pendingReqId = res.requestId ?? 0n;
        if (signal) {
          if (signal.aborted) {
            onAbort();
          } else {
            signal.addEventListener('abort', onAbort, { once: true });
          }
        }
        return;
      }
      if (res.status === NV_HOST_OK) {
        finish(null, res.payload ?? EMPTY_BYTES);
      } else if (res.status === NV_HOST_BUFFER_TOO_SMALL) {
        try {
          finish(null, this.retryBufferTooSmall(serviceId, methodId, request, res.needed ?? 0));
        } catch (e) {
          finish(
            e instanceof DirectError
              ? e
              : new DirectError(ModStatus.InternalError, String(e)),
          );
        }
      } else {
        finish(new DirectError(mapHostError(res.status), `invokeHostService failed: ${res.status}`));
      }
    });
  }

  events(serviceId: number, signal?: AbortSignal): AsyncIterable<NvRawHostEvent> {
    if (this.closed) {
      const ch = new NvEventChannel<NvRawHostEvent>();
      ch.close();
      return ch;
    }
    const ch = new NvEventChannel<NvRawHostEvent>(() => {
      const set = this.channels.get(serviceId);
      if (set) {
        set.delete(ch);
        if (set.size === 0) this.channels.delete(serviceId);
      }
      if (this.channels.size === 0 && this.eventInstalled) {
        this.eventInstalled = false;
        this.retained.clear();
        this.bridge.setHostEventCallback(null);
      }
    }, signal);
    if (!signal?.aborted) {
      let set = this.channels.get(serviceId);
      if (!set) {
        set = new Set();
        this.channels.set(serviceId, set);
      }
      set.add(ch);
      if (!this.eventInstalled) {
        this.eventInstalled = true;
        this.bridge.setHostEventCallback((svcId, evId, flags, payload) => {
          const ev: NvRawHostEvent = { serviceId: svcId, eventId: evId, flags, payload };
          if ((flags & NV_DIRECT_EVENT_FLAG_RETAINED) !== 0) {
            let svcRet = this.retained.get(svcId);
            if (!svcRet) {
              svcRet = new Map();
              this.retained.set(svcId, svcRet);
            }
            svcRet.set(evId, ev);
          }
          const targets = this.channels.get(svcId);
          if (!targets || targets.size === 0) return;
          if (targets.size === 1) {
            for (const target of targets) {
              target.push(ev);
            }
          } else {
            for (const target of Array.from(targets)) {
              target.push(ev);
            }
          }
        });
      } else {
        const cached = this.retained.get(serviceId);
        if (cached) {
          for (const ev of cached.values()) {
            ch.push(ev);
          }
        }
      }
    }
    return ch;
  }

  dispose(): void {
    if (this.closed) return;
    this.closed = true;
    if (this.eventInstalled) {
      this.eventInstalled = false;
      this.bridge.setHostEventCallback(null);
    }
    if (this.ownerTag !== 0n) {
      this.bridge.cancelHostRequest(this.ownerTag, 0n);
    }
    const disposeErr = new DirectError(ModStatus.Cancelled, 'transport disposed');
    for (const rejectPending of Array.from(this.pendingRejects)) {
      rejectPending(disposeErr);
    }
    this.pendingRejects.clear();
    for (const set of Array.from(this.channels.values())) {
      for (const ch of Array.from(set)) {
        ch.close();
      }
    }
    this.channels.clear();
    this.retained.clear();
  }
}
