/**
 * Direct-First Hybrid FFI TypeScript/WASM runtime prelude (`ModStatus`, `DirectError`,
 * `DirectWasmSinkTable`, `DirectByteTransport`, `DirectEventBus`, and strict codec/slice helpers).
 */
import {
  NVE_DIRECT_BATCH_HEADER_SIZE,
  NVE_DIRECT_BATCH_MAX_BYTES,
  NVE_DIRECT_BATCH_MAX_OPS,
  NVE_DIRECT_BATCH_NO_OP_INDEX,
  NVE_DIRECT_BATCH_VERSION,
} from './generated/nve_abi.generated.ts';
import { Key64 } from './key64.ts';
import { UTF8_DECODER, requireWellFormed } from './utf8.ts';
import { WireCodecError, WireReader, WireWriter } from './wire_codec.ts';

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

// ============================================================================
// Direct-First Phase 5 (`#[batchable]`) Command-Buffer Runtime Support
// ============================================================================

let _nextBatchGen = 1;

/** Allocates a process-unique non-zero batch generation token (`0` is skipped on wrap). */
export function nextBatchGen(): number {
  const g = _nextBatchGen;
  _nextBatchGen = g >= 0xffff_ffff ? 1 : g + 1;
  return g;
}

/** Returns `true` for protocol-level batch failure statuses (`Codec/SchemaMismatch/NullHandle/InternalError`). */
export function isBatchProtocolStatus(status: number): boolean {
  return (
    status === ModStatus.Codec ||
    status === ModStatus.SchemaMismatch ||
    status === ModStatus.NullHandle ||
    status === ModStatus.InternalError
  );
}

/** Lossless fail-fast error raised by generated TypeScript `#[batchable]` clients and reply readers. */
export class BatchError extends DirectError {
  readonly opIndex: number | null;
  readonly wrongBatch: boolean;

  constructor(code: number, opIndex: number | null, detail: string, wrongBatch = false) {
    super(code, detail);
    this.name = 'BatchError';
    this.opIndex = opIndex;
    this.wrongBatch = wrongBatch;
  }
}

/** Typed handle indexing one non-void reply inside a `BatchReplyTable`. */
export interface BatchReplyToken<T> {
  readonly replyIdx: number;
  readonly batchGen: number;
  readonly expectedOpcode: number;
  readonly decode: (r: WireReader) => T;
}

function readLeU32At(bytes: Uint8Array, offset: number): number {
  return (
    (bytes[offset]! |
      (bytes[offset + 1]! << 8) |
      (bytes[offset + 2]! << 16) |
      (bytes[offset + 3]! << 24)) >>>
    0
  );
}

/** Validated trailer-indexed batch reply buffer supporting O(1) typed random-access reads. */
export class BatchReplyTable {
  private readonly bytes: Uint8Array;
  private readonly trailerStart: number;
  private readonly replyCount: number;
  private readonly _batchGen: number;

  private constructor(bytes: Uint8Array, trailerStart: number, replyCount: number, batchGen: number) {
    this.bytes = bytes;
    this.trailerStart = trailerStart;
    this.replyCount = replyCount;
    this._batchGen = batchGen;
  }

  static empty(batchGen: number): BatchReplyTable {
    return new BatchReplyTable(new Uint8Array(0), 0, 0, batchGen);
  }

  static parse(bytes: Uint8Array, batchGen: number, expectedReplies: number): BatchReplyTable {
    if (bytes.byteLength > NVE_DIRECT_BATCH_MAX_BYTES) {
      throw new BatchError(ModStatus.Codec, null, 'batch reply buffer exceeds max bytes');
    }
    if (bytes.byteLength === 0) {
      if (expectedReplies === 0) return BatchReplyTable.empty(batchGen);
      throw new BatchError(ModStatus.Codec, null, 'missing batch reply trailer');
    }
    if (expectedReplies <= 0 || bytes.byteLength < 12) {
      throw new BatchError(ModStatus.Codec, null, 'unexpected or truncated batch reply buffer');
    }
    const replyCount = readLeU32At(bytes, bytes.byteLength - 4);
    if (replyCount === 0 || replyCount > NVE_DIRECT_BATCH_MAX_OPS || replyCount !== expectedReplies) {
      throw new BatchError(ModStatus.Codec, null, 'batch reply count mismatch');
    }
    const trailerBytes = (replyCount + 2) * 4;
    if (trailerBytes > bytes.byteLength) {
      throw new BatchError(ModStatus.Codec, null, 'batch reply trailer exceeds buffer');
    }
    const trailerStart = bytes.byteLength - trailerBytes;
    if (readLeU32At(bytes, trailerStart) !== 0) {
      throw new BatchError(ModStatus.Codec, null, 'invalid initial batch reply offset');
    }
    let prev = 0;
    for (let i = 0; i < replyCount; i += 1) {
      const next = readLeU32At(bytes, trailerStart + (i + 1) * 4);
      if (next < prev + 2 || next > trailerStart) {
        throw new BatchError(ModStatus.Codec, null, 'non-monotonic batch reply offset');
      }
      prev = next;
    }
    if (prev !== trailerStart) {
      throw new BatchError(ModStatus.Codec, null, 'batch reply end offset mismatch');
    }
    return new BatchReplyTable(bytes, trailerStart, replyCount, batchGen);
  }

  get length(): number {
    return this.replyCount;
  }

  get isEmpty(): boolean {
    return this.replyCount === 0;
  }

  get batchGen(): number {
    return this._batchGen;
  }

  get rawBytes(): Uint8Array {
    return this.bytes;
  }

  read<T>(token: BatchReplyToken<T>): T {
    if (token.batchGen !== this._batchGen) {
      throw new BatchError(ModStatus.Codec, null, 'batch reply token does not match this batch', true);
    }
    if (token.replyIdx < 0 || token.replyIdx >= this.replyCount) {
      throw new BatchError(ModStatus.Codec, null, 'batch reply token out of bounds');
    }
    const start = readLeU32At(this.bytes, this.trailerStart + token.replyIdx * 4);
    const end = readLeU32At(this.bytes, this.trailerStart + (token.replyIdx + 1) * 4);
    if (end < start || end > this.trailerStart) {
      throw new BatchError(ModStatus.Codec, null, 'corrupt batch reply offset slot');
    }
    const reader = new WireReader(this.bytes.subarray(start, end));
    let opcode: number;
    try {
      opcode = reader.readU16();
    } catch {
      throw new BatchError(ModStatus.Codec, null, 'truncated batch reply opcode');
    }
    if (opcode !== token.expectedOpcode) {
      throw new BatchError(ModStatus.Codec, null, 'batch reply opcode mismatch');
    }
    try {
      const val = token.decode(reader);
      reader.requireEnd();
      return val;
    } catch (err) {
      if (err instanceof BatchError) throw err;
      throw new BatchError(ModStatus.Codec, null, `batch reply payload decode failed: ${String(err)}`);
    }
  }

  get<T>(token: BatchReplyToken<T>): T {
    return this.read(token);
  }
}

/** Single-pass trailer-indexed batch reply encoder for TypeScript hosts. */
export class BatchReplyWriter {
  private readonly writer: WireWriter;
  private readonly offsets: number[] = [];
  private readonly prefixLen: number;
  private finished = false;
  private failed = false;

  constructor(prefixByte?: number) {
    this.writer = new WireWriter(256);
    if (prefixByte !== void 0) {
      this.writer.putU8(prefixByte);
      this.prefixLen = 1;
    } else {
      this.prefixLen = 0;
    }
  }

  get replyCount(): number {
    return this.offsets.length;
  }

  writeReply(opcode: number, encode: (w: WireWriter) => void): void {
    if (this.failed || this.finished || this.offsets.length >= NVE_DIRECT_BATCH_MAX_OPS) {
      this.failed = true;
      throw new BatchError(ModStatus.Codec, null, 'batch reply overflow');
    }
    const payloadOff = this.writer.size - this.prefixLen;
    if (payloadOff > NVE_DIRECT_BATCH_MAX_BYTES) {
      this.failed = true;
      throw new BatchError(ModStatus.Codec, null, 'batch reply exceeds max bytes');
    }
    this.offsets.push(payloadOff);
    this.writer.putU16(opcode);
    try {
      encode(this.writer);
    } catch (err) {
      this.failed = true;
      throw err;
    }
    if (this.writer.size - this.prefixLen > NVE_DIRECT_BATCH_MAX_BYTES) {
      this.failed = true;
      throw new BatchError(ModStatus.Codec, null, 'batch reply exceeds max bytes');
    }
  }

  finish(): Uint8Array {
    if (this.failed) {
      throw new BatchError(ModStatus.Codec, null, 'batch reply writer poisoned');
    }
    if (!this.finished) {
      this.finished = true;
      if (this.offsets.length > 0) {
        const trailerStart = this.writer.size - this.prefixLen;
        const trailerBytes = (this.offsets.length + 2) * 4;
        if (trailerStart > NVE_DIRECT_BATCH_MAX_BYTES || trailerBytes > NVE_DIRECT_BATCH_MAX_BYTES - trailerStart) {
          this.failed = true;
          throw new BatchError(ModStatus.Codec, null, 'batch reply trailer exceeds max bytes');
        }
        for (const off of this.offsets) {
          this.writer.putU32(off);
        }
        this.writer.putU32(trailerStart);
        this.writer.putU32(this.offsets.length);
      }
    }
    return this.writer.toBytes();
  }
}

/** Writes the 16-byte `#[batchable]` command-buffer header using 53-bit-safe `Key64` halves. */
export function writeBatchHeader(w: WireWriter, opCount: number, schemaHash: Key64): void {
  w.putU8(NVE_DIRECT_BATCH_VERSION);
  w.putU8(0);
  w.putU16(0);
  w.putU32(opCount);
  w.putU32(schemaHash.lo);
  w.putU32(schemaHash.hi);
}

/** Validates and parses the 16-byte `#[batchable]` command-buffer header. */
export function readBatchHeader(
  cmds: Uint8Array,
  expectedSchemaHash: Key64,
): { opCount: number; reader: WireReader } {
  if (cmds.byteLength > NVE_DIRECT_BATCH_MAX_BYTES) {
    throw new BatchError(ModStatus.Codec, null, 'batch exceeds max bytes');
  }
  if (cmds.byteLength === 0) {
    return { opCount: 0, reader: new WireReader(new Uint8Array(0)) };
  }
  if (cmds.byteLength < NVE_DIRECT_BATCH_HEADER_SIZE) {
    throw new BatchError(ModStatus.Codec, null, 'truncated batch header');
  }
  const r = new WireReader(cmds);
  const version = r.readU8();
  const flags = r.readU8();
  const reserved = r.readU16();
  const opCount = r.readU32();
  const hashLo = r.readU32();
  const hashHi = r.readU32();
  if (version !== NVE_DIRECT_BATCH_VERSION || flags !== 0 || reserved !== 0) {
    throw new BatchError(ModStatus.Codec, null, 'invalid batch header');
  }
  if (hashLo !== expectedSchemaHash.lo || hashHi !== expectedSchemaHash.hi) {
    throw new BatchError(ModStatus.SchemaMismatch, null, 'batch schema hash mismatch');
  }
  if (opCount > NVE_DIRECT_BATCH_MAX_OPS || opCount * 2 > r.remaining) {
    throw new BatchError(ModStatus.Codec, null, 'invalid batch op count');
  }
  if (opCount === 0 && r.remaining !== 0) {
    throw new BatchError(ModStatus.Codec, null, 'trailing bytes on empty batch');
  }
  return { opCount, reader: r };
}

/** Encodes a `ByteTransport` batch failure frame `[1, failedOp: u32, status: i32, (errStr)?]`. */
export function encodeWireBatchError(failedOp: number, status: number, errMsg?: string): Uint8Array {
  const w = new WireWriter(errMsg !== void 0 ? 16 + errMsg.length : 16);
  w.putU8(1);
  w.putU32(failedOp >>> 0);
  w.putI32(status | 0);
  if (errMsg !== void 0) {
    try {
      w.putStr(errMsg);
    } catch {
      // Keep status-only frame if errMsg contained invalid UTF-16 surrogates.
    }
  }
  return w.toBytes();
}

/** Decodes a `ByteTransport` batch reply frame `[0, replies...]` or throws `BatchError` on `[1, ...]`. */
export function decodeWireBatchReply(reply: Uint8Array, hasStringErr: boolean): Uint8Array {
  if (reply.byteLength === 0) {
    throw new BatchError(ModStatus.Codec, null, 'empty batch reply frame');
  }
  const tag = reply[0]!;
  if (tag === 0) {
    return reply.subarray(1);
  }
  if (tag === 1) {
    const r = new WireReader(reply.subarray(1));
    let failedOp: number;
    let status: number;
    let detail: string;
    try {
      failedOp = r.readU32();
      status = r.readI32();
      detail = hasStringErr && r.remaining > 0 ? r.readStr() : `direct batch failed (${status})`;
      r.requireEnd();
    } catch {
      throw new BatchError(ModStatus.Codec, null, 'malformed batch error frame');
    }
    if (status >= 0) {
      throw new BatchError(ModStatus.Codec, null, 'invalid non-negative batch error status');
    }
    const opIndex = failedOp === NVE_DIRECT_BATCH_NO_OP_INDEX ? null : failedOp;
    throw new BatchError(status, opIndex, detail);
  }
  throw new BatchError(ModStatus.Codec, null, `invalid batch reply frame tag ${tag}`);
}
