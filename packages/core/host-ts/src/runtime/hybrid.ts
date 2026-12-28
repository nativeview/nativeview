/** Hybrid FFI prelude shared by every generated TypeScript / WASM hybrid client. */
import { BIN_VALUE_MAX_DEPTH, BinCodecError, BinReader, BinTag, BinWriter } from '../codec/bin.ts';
import { Key64 } from '../codec/key64.ts';
import { NV_HOST_STATUS } from '../generated/nv_abi.generated.ts';

/** Status of a fallible hybrid FFI trampoline (Rust `NvHybridStatus`, `#[repr(i32)]`). */
export const HybridStatus = { Ok: 0, Err: 1, InvalidArg: 2, SchemaMismatch: 3, NullHandle: 4 } as const;
export type HybridStatus = (typeof HybridStatus)[keyof typeof HybridStatus];

/** Status of `NvHostCallbacks::invoke` / `channel_publish` (Rust `NvHostStatus`, `#[repr(i32)]`). */
export const HostStatus = {
  Ok: NV_HOST_STATUS.OK,
  Pending: NV_HOST_STATUS.PENDING,
  BufferTooSmall: NV_HOST_STATUS.BUFFER_TOO_SMALL,
  Unsupported: NV_HOST_STATUS.UNSUPPORTED,
  PermissionDenied: NV_HOST_STATUS.PERMISSION_DENIED,
  InvalidArg: NV_HOST_STATUS.INVALID_ARG,
  NotFound: NV_HOST_STATUS.NOT_FOUND,
  Cancelled: NV_HOST_STATUS.CANCELLED,
  IoError: NV_HOST_STATUS.IO_ERROR,
  InternalError: NV_HOST_STATUS.INTERNAL_ERROR,
  SchemaMismatch: NV_HOST_STATUS.SCHEMA_MISMATCH,
} as const;
export type HostStatus = (typeof HostStatus)[keyof typeof HostStatus];

/** A hybrid call failed: bad status, schema mismatch, or a remote error message. */
export class HybridError extends Error {
  readonly status: HybridStatus;

  constructor(status: HybridStatus, detail: string) {
    super(`hybrid status ${status}: ${detail}`);
    this.name = 'HybridError';
    this.status = status;
  }

  /** Throws `SchemaMismatch` unless a peer's schema hash equals the generated one. */
  static checkSchema(expected: Key64, actual: Key64): void {
    if (!expected.equals(actual)) throw new HybridError(HybridStatus.SchemaMismatch, `expected ${expected}, got ${actual}`);
  }
}

/** Owned dynamic value in the compact `NvBinValue` encoding; always exactly one valid value. */
export class DynamicValue {
  static readonly NULL = new DynamicValue(Uint8Array.of(BinTag.Null), 0);

  private readonly data: Uint8Array;
  private readonly maxDepth: number;

  private constructor(data: Uint8Array, maxDepth: number) {
    this.data = data;
    this.maxDepth = maxDepth;
  }

  /** Validated copy of `bytes`; throws `BinCodecError` when invalid. */
  static of(bytes: Uint8Array): DynamicValue {
    const maxDepth = BinReader.validate(bytes);
    return new DynamicValue(bytes.slice(), maxDepth);
  }

  /** Reads, validates, and copies the next value from `r`. */
  static read(r: BinReader): DynamicValue {
    const start = r.position;
    const maxDepth = r.checkValue();
    return new DynamicValue(r.bytes.slice(start, r.position), maxDepth);
  }

  /** Copy of the encoded bytes. */
  get bytes(): Uint8Array {
    return this.data.slice();
  }

  /** Exact encoded `NvBinValue` byte length without allocating or copying. */
  get byteLength(): number {
    return this.data.byteLength;
  }

  get tag(): BinTag {
    return this.data[0] as BinTag;
  }

  get isNull(): boolean {
    return this.tag === BinTag.Null;
  }

  /** Maximum container nesting depth contained inside this value (`0` for scalars). */
  get containerDepth(): number {
    return this.maxDepth;
  }

  reader(): BinReader {
    return new BinReader(this.data);
  }

  /**
   * Writes this already-validated `NvBinValue` directly into `w` without copying.
   * Rejects writes whose combined nesting depth would exceed `BIN_VALUE_MAX_DEPTH`.
   */
  writeTo(w: BinWriter): void {
    if (this.maxDepth > 0 && w.containerDepth + this.maxDepth > BIN_VALUE_MAX_DEPTH) {
      throw new BinCodecError('maxDepth', `depth ${w.containerDepth + this.maxDepth}`);
    }
    w.raw(this.data);
  }

  equals(other: DynamicValue): boolean {
    return this.data.length === other.data.length && this.data.every((b, i) => b === other.data[i]);
  }
}

/** Exact encoded `NvBinValue` byte length of `v` without allocating or copying. */
export function dynamicValueByteLen(v: DynamicValue): number {
  return v.byteLength;
}

/** Base linear-memory exports every hybrid WASM module provides. */
export interface HybridWasmExports {
  readonly memory: WebAssembly.Memory;
  nv_hybrid_alloc(len: number): number;
  nv_hybrid_free(ptr: number, len: number): void;
}

const U64_MAX = 2n ** 64n - 1n;

/** Writes a safe integer checked against `[min, max]` as an `NvBinValue` `i64`. */
export function writeIntInRange(w: BinWriter, value: number, min: number, max: number): void {
  if (!(Number.isSafeInteger(min) && Number.isSafeInteger(max) && min <= max)) {
    throw new RangeError(`invalid safe-integer bounds [${min}, ${max}]`);
  }
  if (!(Number.isSafeInteger(value) && value >= min && value <= max)) {
    throw new RangeError(`integer ${value} outside [${min}, ${max}]`);
  }
  w.writeI64Bits(Key64.fromSafeInteger(value));
}

/** Writes an unsigned `u64` `bigint`, rejecting values outside `[0, 2^64 - 1]`. */
export function writeU64Checked(w: BinWriter, value: bigint): void {
  if (value < 0n || value > U64_MAX) throw new RangeError(`${value} is outside u64`);
  w.writeI64(value);
}

/** Reads an `i64` tag and narrows to a JS `number` only within safe bounds `[min, max]` (zero `BigInt` on fast path). */
export function readIntInRange(r: BinReader, min: number, max: number): number {
  if (!(Number.isSafeInteger(min) && Number.isSafeInteger(max) && min <= max)) {
    throw new RangeError(`invalid safe-integer bounds [${min}, ${max}]`);
  }
  const bits = r.readI64Bits();
  const v = bits.toSignedSafeInteger();
  if (v === null || v < min || v > max) {
    throw new RangeError(`i64 ${v ?? bits.toSignedBigInt()} outside [${min}, ${max}]`);
  }
  return v;
}
