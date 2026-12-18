/**
 * Direct-First Hybrid FFI TypeScript/WASM runtime prelude (`ModStatus`, `DirectError`, batch
 * support, and strict codec helpers). The per-instance wasm client runtime is `DirectWasmHost`
 * (`direct_wasm.ts`).
 */
import {
  NV_DIRECT_BATCH_MAX_BYTES,
  NV_DIRECT_BATCH_MAX_OPS,
  NV_DIRECT_BATCH_VERSION,
  NV_MOD_STATUS,
} from '../generated/nv_abi.generated.ts';
import { Key64 } from '../codec/key64.ts';
import { utf8ByteLen } from '../codec/utf8.ts';
import { WireCodecError, WireReader, WireWriter } from '../codec/wire.ts';

export const MAX_WIRE_VEC_ITEMS = 65536 as const;

/** `NvModStatus` in TS naming, every value taken from the generated `NV_MOD_STATUS`. */
export const ModStatus = {
  Ok: NV_MOD_STATUS.OK,
  OkNone: NV_MOD_STATUS.OK_NONE,
  ErrMessage: NV_MOD_STATUS.ERR_MESSAGE,
  Unsupported: NV_MOD_STATUS.UNSUPPORTED,
  PermissionDenied: NV_MOD_STATUS.PERMISSION_DENIED,
  InvalidArg: NV_MOD_STATUS.INVALID_ARG,
  NotFound: NV_MOD_STATUS.NOT_FOUND,
  Cancelled: NV_MOD_STATUS.CANCELLED,
  IoError: NV_MOD_STATUS.IO_ERROR,
  InternalError: NV_MOD_STATUS.INTERNAL_ERROR,
  SchemaMismatch: NV_MOD_STATUS.SCHEMA_MISMATCH,
  NullHandle: NV_MOD_STATUS.NULL_HANDLE,
  Codec: NV_MOD_STATUS.CODEC,
} as const;
/** Fails to compile when the generated `NV_MOD_STATUS` gains a value `ModStatus` lacks. */
type UncoveredModStatus = Exclude<
  (typeof NV_MOD_STATUS)[keyof typeof NV_MOD_STATUS],
  (typeof ModStatus)[keyof typeof ModStatus]
>;
const MOD_STATUS_COMPLETE: [UncoveredModStatus] extends [never] ? true : never = true;
void MOD_STATUS_COMPLETE;
export type ModStatus = (typeof ModStatus)[keyof typeof ModStatus];

/** An `Error` carrying the `ModStatus` a web host failed with. */
export type HostError = Error & { readonly code: ModStatus };

/**
 * The runtime `create<Cap>Host(events, rt)` receives (built by `nativeview-hybrid-web`): every
 * `ModStatus`, `fail(code, message)`, `fromDomError(err, fallback)` mapping DOM exception
 * names (`NotAllowedError` / `SecurityError` / `PermissionDeniedError` -> `PermissionDenied`,
 * `NotFoundError` / `DevicesNotFoundError` -> `NotFound`, `OverconstrainedError` / `TypeError` ->
 * `InvalidArg`, `NotSupportedError` -> `Unsupported`, `AbortError` -> `Cancelled`, else `fallback`),
 * zero-alloc `utf8ByteLen(s)`, and `ownedSession(sessions, surface, sessionId, notFoundError)`.
 */
export type HybridHostRuntime = Readonly<typeof ModStatus> & {
  fail(code: ModStatus, message: string): HostError;
  fromDomError(err: unknown, fallback: ModStatus): HostError;
  utf8ByteLen(s: string): number;
  ownedSession<S extends { readonly owner: bigint }>(
    sessions: ReadonlyMap<number, S>,
    surface: bigint,
    sessionId: number,
    notFoundError: HostError,
  ): S;
};

/** Returns session `sessionId` when `surface` may drive it (owner, or either side `0n`). */
export function ownedSession<S extends { readonly owner: bigint }>(
  sessions: ReadonlyMap<number, S>,
  surface: bigint,
  sessionId: number,
  notFoundError: HostError,
): S {
  const s = sessions.get(sessionId);
  if (!s || (surface !== 0n && s.owner !== 0n && s.owner !== surface)) throw notFoundError;
  return s;
}

/** Creates a standard `HybridHostRuntime` for browser/Node embedders calling `create<Cap>Host`. */
export function createHybridHostRuntime(): HybridHostRuntime {
  const fail = (code: ModStatus, message: string): HostError =>
    Object.assign(new Error(message), { code });
  const fromDomError = (err: unknown, fallback: ModStatus): HostError => {
    const name = err instanceof Error ? err.name : '';
    const msg = err instanceof Error ? err.message : String(err);
    switch (name) {
      case 'NotAllowedError':
      case 'SecurityError':
      case 'PermissionDeniedError':
        return fail(ModStatus.PermissionDenied, msg);
      case 'NotFoundError':
      case 'DevicesNotFoundError':
        return fail(ModStatus.NotFound, msg);
      case 'OverconstrainedError':
      case 'TypeError':
        return fail(ModStatus.InvalidArg, msg);
      case 'NotSupportedError':
        return fail(ModStatus.Unsupported, msg);
      case 'AbortError':
        return fail(ModStatus.Cancelled, msg);
      default:
        return fail(fallback, msg);
    }
  };
  return {
    ...ModStatus,
    fail,
    fromDomError,
    utf8ByteLen,
    ownedSession,
  };
}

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

export function decodeBoolAbi(raw: number): boolean {
  if (raw === 0) return false;
  if (raw === 1) return true;
  throw new DirectError(ModStatus.Codec, `invalid ABI bool byte ${raw}`);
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
    if (bytes.byteLength > NV_DIRECT_BATCH_MAX_BYTES) {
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
    if (replyCount === 0 || replyCount > NV_DIRECT_BATCH_MAX_OPS || replyCount !== expectedReplies) {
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

/** Writes the 16-byte `#[batchable]` command-buffer header using 53-bit-safe `Key64` halves. */
export function writeBatchHeader(w: WireWriter, opCount: number, schemaHash: Key64): void {
  w.putU8(NV_DIRECT_BATCH_VERSION);
  w.putU8(0);
  w.putU16(0);
  w.putU32(opCount);
  w.putU32(schemaHash.lo);
  w.putU32(schemaHash.hi);
}
