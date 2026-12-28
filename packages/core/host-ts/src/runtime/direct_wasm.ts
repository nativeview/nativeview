/**
 * Per-instance runtime of generated `<Pascal>Client.fromWasm(...)` backends (JS -> Rust `wasm32` exports):
 * cached linear-memory views, a stack-disciplined argument scratch region, allocation-free
 * synchronous result frames, and the async completion token table.
 *
 * Per call, a generated client:
 * - passes scalars as typed wasm values (no buffers at all);
 * - encodes strings with `TextEncoder.encodeInto` straight into scratch (strict: lone surrogates
 *   are rejected first), copies foreign bytes into scratch, and passes bytes that already view
 *   this instance's memory by pointer (borrowed input, zero copies);
 * - receives sink results inside the `nv_direct` import itself: strings decode straight from the
 *   wasm-memory view, wire values decode through one shared in-place `WireReader`, bytes are
 *   copied exactly once (Rust frees the buffer when the sink returns).
 *
 * Scratch is claimed by bumping `top` and released by restoring a `mark()`, so nested calls (a
 * Rust export calling an import that re-enters a client) stack above their caller. Arguments
 * larger than the free scratch spill to `nv_hybrid_alloc` and are freed on release. Views are
 * revalidated against `memory.buffer` identity, which changes whenever `memory.grow` runs.
 */
import type { HybridWasmExports } from './hybrid.ts';
import { UTF8_DECODER } from '../codec/utf8.ts';
import { EMPTY_BYTES, WireReader, WireWriter } from '../codec/wire.ts';
import { DirectError, ModStatus } from './direct_hybrid.ts';
import { NvEventChannel, type NvRawHostEvent } from './service_transport.ts';

/** Bytes of argument scratch claimed from `nv_hybrid_alloc` once per instance. */
export const WASM_SCRATCH_BYTES = 64 * 1024;
/** Sink ids with this bit address a synchronous result frame (`bit 0`: 0 = ok, 1 = err). */
const FRAME_SINK_BIT = 0x4000_0000;
const FRAME_INDEX_MAX = (FRAME_SINK_BIT >>> 1) - 1;
const SPILL_SHIFT = 0x1_0000_0000;
const UTF8_ENCODER = new TextEncoder();
const EMPTY_BUFFER = new ArrayBuffer(0);

/** How a synchronous ok sink payload decodes. */
export const WasmOut = { Str: 0, Bytes: 1, Wire: 2 } as const;
export type WasmOut = (typeof WasmOut)[keyof typeof WasmOut];

export type WasmAsyncDoneFn = (requestId: bigint, status: number, ptr: number, len: number) => void;
export type WireDecodeFn = (r: WireReader) => unknown;

/** Ok sink id of frame `f`. */
export function okSink(f: number): number {
  return FRAME_SINK_BIT | (f << 1);
}

/** Err sink id of frame `f`. */
export function errSink(f: number): number {
  return FRAME_SINK_BIT | (f << 1) | 1;
}

export class DirectWasmHost {
  private wasm: HybridWasmExports | null = null;
  private buffer: ArrayBufferLike = EMPTY_BUFFER;
  private u8 = new Uint8Array(0);
  private dv = new DataView(EMPTY_BUFFER);
  private shared = false;
  private readonly reader = new WireReader(new Uint8Array(0));
  private readonly wireWriter = new WireWriter(256);
  /** True from `writer()` until its bytes are staged; a nested encode gets a fresh writer. */
  private writerBusy = false;
  /** Sink calls that named a frame no longer open (a misbehaving export), for diagnostics. */
  staleSinkCalls = 0;

  private scratchBase = 0;
  private scratchEnd = 0;
  private top = 0;
  private readonly spillPtr: number[] = [];
  private readonly spillLen: number[] = [];
  /** Byte length of the last `str` / `bytes` argument. */
  len = 0;

  private depth = 0;
  private readonly okKind: number[] = [];
  private readonly okDecode: (WireDecodeFn | null)[] = [];
  private readonly okValue: unknown[] = [];
  private readonly okCalls: number[] = [];
  private readonly errValue: (string | null)[] = [];
  private readonly errCalls: number[] = [];
  private readonly fault: boolean[] = [];

  private nextAsyncId = 1;
  private readonly asyncSinks = new Map<number, WasmAsyncDoneFn>();
  private readonly eventListeners = new Map<number, Set<NvEventChannel<NvRawHostEvent>>>();
  private readonly retainedEvents = new Map<number, Map<number, NvRawHostEvent>>();

  /** Open async completions plus open synchronous frames (0 between calls). */
  get liveCount(): number {
    return this.asyncSinks.size + this.depth;
  }

  imports(): {
    nv_direct: {
      nv_wasm_bytes_sink: (cbId: number, ptr: number, len: number) => void;
      nv_wasm_async_done: (cbId: number, requestId: bigint, status: number, ptr: number, len: number) => void;
      nv_wasm_direct_event_emit: (serviceId: number, eventId: number, flags: number, ptr: number, len: number) => number;
    };
  } {
    return {
      nv_direct: {
        nv_wasm_bytes_sink: (cbId: number, ptr: number, len: number): void => {
          this.deliver(cbId >>> 0, ptr >>> 0, len >>> 0);
        },
        nv_wasm_async_done: (cbId: number, requestId: bigint, status: number, ptr: number, len: number): void => {
          const id = cbId >>> 0;
          const fn = this.asyncSinks.get(id);
          if (fn !== void 0) {
            this.asyncSinks.delete(id);
            fn(requestId, status | 0, ptr >>> 0, len >>> 0);
          }
        },
        nv_wasm_direct_event_emit: (serviceId: number, eventId: number, flags: number, ptr: number, len: number): number => {
          return this.emitDirectEvent(serviceId >>> 0, eventId >>> 0, flags >>> 0, ptr >>> 0, len >>> 0);
        },
      },
    };
  }

  /** Whether `serviceId` currently has any active event subscribers. */
  hasEventListeners(serviceId: number): boolean {
    const listeners = this.eventListeners.get(serviceId >>> 0);
    return listeners !== void 0 && listeners.size > 0;
  }

  /** Delivers a wire-encoded event payload directly without bouncing it through WASM memory. */
  emitHostEvent(serviceId: number, eventId: number, flags: number, payload: Uint8Array): void {
    const sid = serviceId >>> 0;
    const eid = eventId >>> 0;
    const f = flags >>> 0;
    const retained = (f & 1) !== 0;
    const listeners = this.eventListeners.get(sid);
    if (!retained && (!listeners || listeners.size === 0)) {
      return;
    }
    const ev: NvRawHostEvent = { serviceId: sid, eventId: eid, flags: f, payload };
    if (retained) {
      let byEvent = this.retainedEvents.get(sid);
      if (!byEvent) {
        byEvent = new Map<number, NvRawHostEvent>();
        this.retainedEvents.set(sid, byEvent);
      }
      byEvent.set(eid, ev);
    }
    if (listeners) {
      for (const ch of Array.from(listeners)) {
        ch.push(ev);
      }
    }
  }

  /** Receives one push event emitted from Rust WASM (`nv_direct.nv_wasm_direct_event_emit`). */
  private emitDirectEvent(serviceId: number, eventId: number, flags: number, ptr: number, len: number): number {
    const view = this.bytesView();
    if (len > 0 && (ptr === 0 || ptr + len > view.byteLength)) {
      return ModStatus.InvalidArg;
    }
    const retained = (flags & 1) !== 0;
    if (!retained && !this.hasEventListeners(serviceId)) {
      return ModStatus.Ok;
    }
    const payload = len === 0 ? EMPTY_BYTES : view.slice(ptr, ptr + len);
    this.emitHostEvent(serviceId, eventId, flags, payload);
    return ModStatus.Ok;
  }

  /** Subscribes to push events emitted by `serviceId` (replaying any retained snapshots first). */
  events(serviceId: number, signal?: AbortSignal): AsyncIterable<NvRawHostEvent> {
    const sid = serviceId >>> 0;
    let listeners = this.eventListeners.get(sid);
    if (!listeners) {
      listeners = new Set<NvEventChannel<NvRawHostEvent>>();
      this.eventListeners.set(sid, listeners);
    }
    const set = listeners;
    const ch = new NvEventChannel<NvRawHostEvent>(() => {
      set.delete(ch);
      if (set.size === 0 && this.eventListeners.get(sid) === set) {
        this.eventListeners.delete(sid);
      }
    }, signal);
    if (signal?.aborted) {
      return ch;
    }
    set.add(ch);
    const retained = this.retainedEvents.get(sid);
    if (retained) {
      for (const ev of retained.values()) {
        ch.push(ev);
      }
    }
    return ch;
  }

  /** Binds the instance's exports; every client of one host shares one instance. */
  attach(wasm: HybridWasmExports): void {
    if (this.wasm === null) {
      this.wasm = wasm;
      this.shared = typeof SharedArrayBuffer !== 'undefined' && wasm.memory.buffer instanceof SharedArrayBuffer;
      return;
    }
    if (this.wasm.memory !== wasm.memory) {
      throw new DirectError(ModStatus.InvalidArg, 'DirectWasmHost is bound to another wasm instance');
    }
  }

  private exports(): HybridWasmExports {
    if (this.wasm === null) throw new DirectError(ModStatus.InternalError, 'DirectWasmHost is not attached');
    return this.wasm;
  }

  /** The current `Uint8Array` over all of linear memory (refreshed after `memory.grow`). */
  bytesView(): Uint8Array {
    const buf = this.exports().memory.buffer;
    if (buf !== this.buffer) {
      this.buffer = buf;
      this.u8 = new Uint8Array(buf);
      this.dv = new DataView(buf);
    }
    return this.u8;
  }

  /** The current `DataView` over all of linear memory (refreshed after `memory.grow`). */
  dataView(): DataView {
    this.bytesView();
    return this.dv;
  }

  // ---- scratch ------------------------------------------------------------------------------

  /**
   * Scratch state to restore with [`release`]; encodes the scratch top and the spill depth.
   * The first mark claims the scratch region, so a mark is always a real scratch address.
   */
  mark(): number {
    if (this.scratchBase === 0) this.initScratch();
    return this.spillPtr.length * SPILL_SHIFT + this.top;
  }

  /** Releases every scratch claim and spill made since `mark`. */
  release(mark: number): void {
    const spills = Math.floor(mark / SPILL_SHIFT);
    this.top = mark - spills * SPILL_SHIFT;
    if (this.top === this.scratchBase) this.writerBusy = false;
    while (this.spillPtr.length > spills) {
      this.exports().nv_hybrid_free(this.spillPtr.pop()!, this.spillLen.pop()!);
    }
  }

  /** Claims `n` 8-aligned bytes (scratch, else a spill) and returns their address. */
  claim(n: number): number {
    if (this.scratchBase === 0) this.initScratch();
    const at = (this.top + 7) & ~7;
    if (at + n <= this.scratchEnd) {
      this.top = at + n;
      return at;
    }
    const ptr = this.exports().nv_hybrid_alloc(n) >>> 0;
    if (ptr === 0) throw new DirectError(ModStatus.InternalError, `WASM allocation of ${n} bytes failed`);
    this.spillPtr.push(ptr);
    this.spillLen.push(n);
    return ptr;
  }

  private initScratch(): void {
    const base = this.exports().nv_hybrid_alloc(WASM_SCRATCH_BYTES) >>> 0;
    if (base === 0) throw new DirectError(ModStatus.InternalError, 'WASM scratch allocation failed');
    this.scratchBase = base;
    this.scratchEnd = base + WASM_SCRATCH_BYTES;
    this.top = base;
  }

  /** Strict UTF-8 `s` in linear memory; returns its address, `len` holds its byte length. */
  str(s: string): number {
    if (!s.isWellFormed()) throw new DirectError(ModStatus.InvalidArg, 'string argument holds a lone surrogate');
    const units = s.length;
    if (units === 0) {
      this.len = 0;
      return 0;
    }
    if (this.scratchBase === 0) this.initScratch();
    const at = this.top;
    const free = this.scratchEnd - at;
    if (free === 0) return this.strSpill(s, 0, 0, 0);
    // Mostly-ASCII text fits even when the 3-bytes-per-unit worst case does not.
    const r = UTF8_ENCODER.encodeInto(s, this.bytesView().subarray(at, at + Math.min(free, units * 3)));
    if (r.read === units) {
      this.top = at + r.written;
      this.len = r.written;
      return at;
    }
    return this.strSpill(s, at, r.read, r.written);
  }

  /** Spills `s` whose first `read` units are already encoded as `written` bytes at `at`. */
  private strSpill(s: string, at: number, read: number, written: number): number {
    const cap = written + (s.length - read) * 3;
    const ptr = this.claim(cap);
    const mem = this.bytesView();
    if (written > 0) mem.copyWithin(ptr, at, at + written);
    const rest = UTF8_ENCODER.encodeInto(s.substring(read), mem.subarray(ptr + written, ptr + cap));
    this.len = written + rest.written;
    return ptr;
  }

  /**
   * `b` in linear memory: a string is encoded once by {@link str}; bytes are copied once, or passed
   * by pointer when they already view this memory (borrowed input: Rust reads it during the call
   * only, and the caller must not resize or overwrite that region before the call returns).
   */
  bytes(b: Uint8Array | string): number {
    if (typeof b === 'string') return this.str(b);
    if (this.writerBusy && this.wireWriter.owns(b)) this.writerBusy = false;
    if ('detached' in b.buffer && b.buffer.detached) throw new DirectError(ModStatus.InvalidArg, 'bytes argument views a detached buffer');
    const n = b.byteLength;
    this.len = n;
    if (n === 0) return 0;
    const mem = this.bytesView();
    if (b.buffer === mem.buffer) return b.byteOffset;
    const ptr = this.claim(n);
    this.bytesView().set(b, ptr);
    return ptr;
  }

  /** The shared argument writer, cleared (encode, then pass `bytes(writer.asView())`). */
  writer(): WireWriter {
    if (this.writerBusy) return new WireWriter(64);
    this.writerBusy = true;
    this.wireWriter.clear();
    return this.wireWriter;
  }

  /** The shared reader over `[ptr, ptr + len)` of linear memory; decoded values own their bytes. */
  readAt(ptr: number, len: number): WireReader {
    const mem = this.bytesView();
    if (len > 0 && (ptr === 0 || ptr + len > mem.byteLength)) {
      throw new DirectError(ModStatus.Codec, `invalid WASM slice ptr=${ptr} len=${len}`);
    }
    if (this.shared) {
      const copy = mem.slice(ptr, ptr + len);
      return this.reader.reset(copy, new DataView(copy.buffer), 0, len, false);
    }
    return this.reader.reset(mem, this.dv, ptr, ptr + len, true);
  }

  /** Strict UTF-8 string at `[ptr, ptr + len)` (decoded in place unless memory is shared). */
  readStr(ptr: number, len: number): string {
    if (len === 0) return '';
    const mem = this.checkedView(ptr, len);
    const src = this.shared ? mem.slice(ptr, ptr + len) : mem.subarray(ptr, ptr + len);
    try {
      return UTF8_DECODER.decode(src);
    } catch {
      throw new DirectError(ModStatus.Codec, `invalid UTF-8 (${len} bytes)`);
    }
  }

  /** Owned copy of `[ptr, ptr + len)`. */
  readBytes(ptr: number, len: number): Uint8Array<ArrayBuffer> {
    if (len === 0) return new Uint8Array(0);
    return this.checkedView(ptr, len).slice(ptr, ptr + len);
  }

  private checkedView(ptr: number, len: number): Uint8Array {
    const mem = this.bytesView();
    if (ptr === 0 || ptr + len > mem.byteLength) {
      throw new DirectError(ModStatus.Codec, `invalid WASM slice ptr=${ptr} len=${len}`);
    }
    return mem;
  }

  // ---- synchronous result frames ------------------------------------------------------------

  /** Opens a result frame whose ok sink decodes as `kind` (`decode` for `WasmOut.Wire`). */
  enter(kind: WasmOut, decode: WireDecodeFn | null): number {
    const f = this.depth;
    if (f > FRAME_INDEX_MAX) throw new DirectError(ModStatus.InternalError, 'direct call nesting too deep');
    this.depth = f + 1;
    this.okKind[f] = kind;
    this.okDecode[f] = decode;
    this.okValue[f] = void 0;
    this.okCalls[f] = 0;
    this.errValue[f] = null;
    this.errCalls[f] = 0;
    this.fault[f] = false;
    return f;
  }

  /** Closes frame `f` (and any frame a throwing nested call left open). */
  leave(f: number): void {
    for (let i = f; i < this.depth; i += 1) {
      this.okValue[i] = void 0;
      this.okDecode[i] = null;
    }
    this.depth = f;
  }

  /** Whether a sink of frame `f` was called twice or carried a bad payload. */
  faulted(f: number): boolean {
    return this.fault[f]!;
  }

  /** Throws `Codec` when frame `f` [`faulted`]. */
  checkFrame(f: number): void {
    if (this.fault[f]) throw new DirectError(ModStatus.Codec, 'sink protocol violation');
  }

  okCalled(f: number): boolean {
    return this.okCalls[f] !== 0;
  }

  errCalled(f: number): boolean {
    return this.errCalls[f] !== 0;
  }

  /** The non-empty error message of frame `f`, else `null`. */
  errText(f: number): string | null {
    const msg = this.errValue[f];
    return msg !== null && msg !== void 0 && msg.length > 0 ? msg : null;
  }

  /** The decoded ok payload of frame `f`. */
  ok(f: number): unknown {
    return this.okValue[f];
  }

  /** The error message of frame `f` (or the generic status text). */
  errMessage(f: number, status: number): string {
    return this.errText(f) ?? `direct FFI error ${status}`;
  }

  private deliver(id: number, ptr: number, len: number): void {
    if ((id & FRAME_SINK_BIT) === 0) return;
    const f = (id & ~FRAME_SINK_BIT) >>> 1;
    if (f >= this.depth) {
      this.staleSinkCalls += 1;
      return;
    }
    const isErr = (id & 1) === 1;
    try {
      const calls = isErr ? this.errCalls : this.okCalls;
      const prior = calls[f]!;
      calls[f] = prior + 1;
      if (prior !== 0) throw new Error('sink called twice');
      if (isErr) {
        this.errValue[f] = this.readStr(ptr, len);
        return;
      }
      const kind = this.okKind[f];
      if (kind === WasmOut.Str) {
        this.okValue[f] = this.readStr(ptr, len);
      } else if (kind === WasmOut.Bytes) {
        this.okValue[f] = this.readBytes(ptr, len);
      } else {
        const r = this.readAt(ptr, len);
        const value = this.okDecode[f]!(r);
        r.requireEnd();
        this.okValue[f] = value;
      }
    } catch {
      // Never throw through wasm frames: Rust destructors would not run.
      this.fault[f] = true;
    }
  }

  // ---- async completions --------------------------------------------------------------------

  registerAsync(fn: WasmAsyncDoneFn): number {
    for (let i = 0; i < 65536; i += 1) {
      const id = this.nextAsyncId;
      this.nextAsyncId = id >= FRAME_SINK_BIT - 1 ? 1 : id + 1;
      if (!this.asyncSinks.has(id)) {
        this.asyncSinks.set(id, fn);
        return id;
      }
    }
    throw new DirectError(ModStatus.InternalError, 'DirectWasmHost async table exhausted');
  }

  removeAsync(id: number): void {
    this.asyncSinks.delete(id >>> 0);
  }
}

/** Per-call options of generated async client methods. */
export interface DirectCallOptions {
  /** Aborting cancels the pending call (its Rust `<method>_cancel`) and rejects with `Cancelled`. */
  signal?: AbortSignal;
}

const NO_UNWATCH = (): void => {};

/** Runs `fn` once when `signal` aborts; returns the unsubscribe function. */
export function onAbort(signal: AbortSignal | undefined, fn: () => void): () => void {
  if (signal === undefined) return NO_UNWATCH;
  if (signal.aborted) {
    queueMicrotask(fn);
    return NO_UNWATCH;
  }
  signal.addEventListener('abort', fn, { once: true });
  return () => signal.removeEventListener('abort', fn);
}
