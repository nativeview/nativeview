/**
 * Positional little-endian binary codec (`WireWriter` / `WireReader`) bit-identical to Rust
 * `nativeview-codec` (`ByteWriter` / `ByteReader`). Erasable TypeScript, zero dependencies.
 */
import { UTF8_DECODER, UTF8_ENCODER, UTF8_LOOP_MAX_UNITS, encodeUtf8Into, encodeUtf8Strict, requireWellFormed, utf8ByteLen } from './utf8.ts';

/** Shared immutable empty byte buffer (0 allocations for empty requests/replies). */
export const EMPTY_BYTES: Uint8Array = new Uint8Array(0);
const OPT_NONE_BYTES: Uint8Array = new Uint8Array([0]);

export const WIRE_DEFAULT_MAX_BYTES = 16 * 1024 * 1024;
export const WIRE_DEFAULT_MAX_ITEMS = 65536;
export const WIRE_DEFAULT_MAX_DEPTH = 64;

export type WireCodecErrorKind =
  | 'truncated'
  | 'trailingBytes'
  | 'badBool'
  | 'invalidUtf8'
  | 'invalidEnum'
  | 'lenOverflow'
  | 'depthExceeded'
  | 'invalidHandle';

export class WireCodecError extends Error {
  readonly kind: WireCodecErrorKind;

  constructor(kind: WireCodecErrorKind, detail: string) {
    super(`wire codec ${kind}: ${detail}`);
    this.name = 'WireCodecError';
    this.kind = kind;
  }
}

const f32Scratch = new ArrayBuffer(4);
const f32View = new DataView(f32Scratch);
const f64Scratch = new ArrayBuffer(8);
const f64View = new DataView(f64Scratch);

export function canonicalF32Bits(v: number): number {
  if (Number.isNaN(v)) return 0x7fc0_0000;
  if (v === 0) return 0;
  f32View.setFloat32(0, v, true);
  return f32View.getUint32(0, true);
}

export function canonicalF64Bits(v: number): bigint {
  if (Number.isNaN(v)) return 0x7ff8_0000_0000_0000n;
  if (v === 0) return 0n;
  f64View.setFloat64(0, v, true);
  return f64View.getBigUint64(0, true);
}

/** Shared growable little-endian byte buffer used by both `WireWriter` and `BinWriter`. */
export class LeByteWriter {
  protected buf: Uint8Array;
  protected view: DataView;
  protected len = 0;

  constructor(initialCapacity = 64) {
    this.buf = new Uint8Array(Math.max(initialCapacity, 16));
    this.view = new DataView(this.buf.buffer);
  }

  toBytes(): Uint8Array {
    return this.buf.slice(0, this.len);
  }

  protected ensure(extra: number): void {
    const needed = this.len + extra;
    if (needed <= this.buf.length) return;
    let next = this.buf.length;
    while (next < needed) next *= 2;
    const grown = new Uint8Array(next);
    grown.set(this.buf);
    this.buf = grown;
    this.view = new DataView(grown.buffer);
  }

  protected writeLeU8(v: number): void {
    this.ensure(1);
    this.buf[this.len++] = v & 0xff;
  }

  protected writeLeU16(v: number): void {
    this.ensure(2);
    this.view.setUint16(this.len, v & 0xffff, true);
    this.len += 2;
  }

  protected writeLeU32(v: number): void {
    this.ensure(4);
    this.view.setUint32(this.len, v >>> 0, true);
    this.len += 4;
  }
}

export class WireWriter extends LeByteWriter {
  clear(): void {
    this.len = 0;
  }

  get size(): number {
    return this.len;
  }

  asView(): Uint8Array {
    return this.buf.subarray(0, this.len);
  }

  /** Whether `view` looks into this writer's current buffer (no allocation). */
  owns(view: Uint8Array): boolean {
    return view.buffer === this.buf.buffer;
  }

  patchU32(offset: number, v: number): void {
    if (!Number.isSafeInteger(offset) || offset < 0 || offset > this.len - 4) {
      throw new WireCodecError('lenOverflow', `patchU32 offset ${offset}`);
    }
    this.view.setUint32(offset, v >>> 0, true);
  }

  putRaw(bytes: Uint8Array): void {
    if (bytes.length === 0) return;
    this.ensure(bytes.length);
    this.buf.set(bytes, this.len);
    this.len += bytes.length;
  }

  putU8(v: number): void {
    this.writeLeU8(v);
  }

  putBool(v: boolean): void {
    this.writeLeU8(v ? 1 : 0);
  }

  putU16(v: number): void {
    this.writeLeU16(v);
  }

  putU32(v: number): void {
    this.writeLeU32(v);
  }

  putI32(v: number): void {
    this.ensure(4);
    this.view.setInt32(this.len, v | 0, true);
    this.len += 4;
  }

  putU64(v: bigint): void {
    this.ensure(8);
    this.view.setBigUint64(this.len, BigInt.asUintN(64, v), true);
    this.len += 8;
  }

  /** Encodes a non-negative `usize` as LE `u64`, rejecting negative or non-safe-integer values. */
  putUsize(v: number | bigint): void {
    if (typeof v === 'number') {
      if (!Number.isSafeInteger(v) || v < 0) {
        throw new WireCodecError('lenOverflow', `invalid usize: ${v}`);
      }
      this.putU64(BigInt(v));
      return;
    }
    if (v < 0n || v > 0xffff_ffff_ffff_ffffn) {
      throw new WireCodecError('lenOverflow', `invalid usize: ${v}`);
    }
    this.putU64(v);
  }

  putI64(v: bigint): void {
    this.ensure(8);
    this.view.setBigInt64(this.len, BigInt.asIntN(64, v), true);
    this.len += 8;
  }

  putF32(v: number): void {
    this.putU32(canonicalF32Bits(v));
  }

  putF64(v: number): void {
    this.putU64(canonicalF64Bits(v));
  }

  putLen(n: number): void {
    if (!Number.isSafeInteger(n) || n < 0 || n > 0xffff_ffff) {
      throw new WireCodecError('lenOverflow', `${n}`);
    }
    this.putU32(n);
  }

  /** Length-prefixed bytes; a string is encoded once, as strict UTF-8, into this writer's buffer. */
  putBytes(bytes: Uint8Array | string): void {
    if (typeof bytes === 'string') {
      this.putStr(bytes);
      return;
    }
    if (bytes.byteLength > WIRE_DEFAULT_MAX_BYTES) {
      throw new WireCodecError('lenOverflow', `${bytes.byteLength}`);
    }
    this.putLen(bytes.length);
    this.putRaw(bytes);
  }

  putStr(s: string): void {
    requireWellFormed(s);
    const n = s.length;
    if (n === 0) {
      this.putLen(0);
      return;
    }
    if (n > WIRE_DEFAULT_MAX_BYTES) throw new WireCodecError('lenOverflow', `${n}`);
    let written: number;
    if (n <= UTF8_LOOP_MAX_UNITS) {
      this.ensure(4 + n * 3);
      written = encodeUtf8Into(s, this.buf, this.len + 4);
    } else {
      // One native encode into room for ASCII; only the part that did not fit needs more.
      const at = this.len + 4;
      this.ensure(4 + n);
      const first = UTF8_ENCODER.encodeInto(s, this.buf.subarray(at));
      written = first.written;
      if (first.read < n) {
        // Room for the worst case, but never past the cap: a rest that does not fit is too long.
        const rest = s.substring(first.read);
        this.ensure(4 + Math.min(written + rest.length * 3, WIRE_DEFAULT_MAX_BYTES + 3));
        const second = UTF8_ENCODER.encodeInto(rest, this.buf.subarray(at + written));
        written = second.read === rest.length ? written + second.written : WIRE_DEFAULT_MAX_BYTES + 1;
      }
      if (written > WIRE_DEFAULT_MAX_BYTES) throw new WireCodecError('lenOverflow', `${n} UTF-16 units`);
    }
    this.view.setUint32(this.len, written, true);
    this.len += 4 + written;
  }
}

export class WireReader {
  private bytes: Uint8Array;
  private view: DataView;
  private pos = 0;
  private end: number;
  private depth = 0;
  /** Whether `bytes` is memory whose owner may reuse or free it after decoding. */
  private borrowed = false;

  constructor(bytes: Uint8Array) {
    this.bytes = bytes;
    this.view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    this.end = bytes.byteLength;
  }

  /**
   * Re-targets this reader at `[start, end)` of `bytes` (with `view` over the same range origin),
   * so one reader decodes in place from cached wasm-memory views without allocating. Set `borrowed`
   * when that memory is reused or freed after decoding: decoded byte fields are then copied out.
   */
  reset(bytes: Uint8Array, view: DataView, start: number, end: number, borrowed: boolean): this {
    this.borrowed = borrowed;
    this.bytes = bytes;
    this.view = view;
    this.pos = start;
    this.end = end;
    this.depth = 0;
    return this;
  }

  get remaining(): number {
    return this.end - this.pos;
  }

  enterDepth(): void {
    if (this.depth >= WIRE_DEFAULT_MAX_DEPTH) {
      throw new WireCodecError('depthExceeded', `depth ${this.depth}`);
    }
    this.depth += 1;
  }

  leaveDepth(): void {
    if (this.depth > 0) {
      this.depth -= 1;
    }
  }

  requireEnd(): void {
    if (this.pos !== this.end) {
      throw new WireCodecError('trailingBytes', `${this.remaining}`);
    }
  }

  private ensure(n: number): void {
    if (n < 0 || n > this.end - this.pos) {
      throw new WireCodecError('truncated', `needed ${n}, remaining ${this.remaining}`);
    }
  }

  readExact(n: number): Uint8Array {
    this.ensure(n);
    const slice = this.bytes.subarray(this.pos, this.pos + n);
    this.pos += n;
    return slice;
  }

  readU8(): number {
    this.ensure(1);
    return this.view.getUint8(this.pos++);
  }

  readBool(): boolean {
    const b = this.readU8();
    if (b === 0) return false;
    if (b === 1) return true;
    throw new WireCodecError('badBool', `${b}`);
  }

  readU16(): number {
    this.ensure(2);
    const v = this.view.getUint16(this.pos, true);
    this.pos += 2;
    return v;
  }

  readU32(): number {
    this.ensure(4);
    const v = this.view.getUint32(this.pos, true);
    this.pos += 4;
    return v;
  }

  readI32(): number {
    this.ensure(4);
    const v = this.view.getInt32(this.pos, true);
    this.pos += 4;
    return v;
  }

  readU64(): bigint {
    this.ensure(8);
    const v = this.view.getBigUint64(this.pos, true);
    this.pos += 8;
    return v;
  }

  readI64(): bigint {
    this.ensure(8);
    const v = this.view.getBigInt64(this.pos, true);
    this.pos += 8;
    return v;
  }

  readF32(): number {
    const bits = this.readU32();
    f32View.setUint32(0, bits, true);
    const v = f32View.getFloat32(0, true);
    f32View.setUint32(0, canonicalF32Bits(v), true);
    return f32View.getFloat32(0, true);
  }

  readF64(): number {
    const bits = this.readU64();
    f64View.setBigUint64(0, bits, true);
    const v = f64View.getFloat64(0, true);
    f64View.setBigUint64(0, canonicalF64Bits(v), true);
    return f64View.getFloat64(0, true);
  }

  /** Bytes the caller may keep: a view of an owned buffer, or a copy out of borrowed memory. */
  readBytes(): Uint8Array {
    const view = this.readBytesView();
    return this.borrowed ? view.slice() : view;
  }

  /** Bytes that are only valid while decoding. */
  readBytesView(): Uint8Array {
    const len = this.readU32();
    if (len > WIRE_DEFAULT_MAX_BYTES) {
      throw new WireCodecError('lenOverflow', `${len}`);
    }
    return this.readExact(len);
  }

  readStr(): string {
    const slice = this.readBytesView();
    try {
      return UTF8_DECODER.decode(slice);
    } catch {
      throw new WireCodecError('invalidUtf8', `byte length ${slice.byteLength}`);
    }
  }
}

/** Decodes a raw UTF-8 byte buffer strictly. */
export function decodeRawStr(bytes: Uint8Array): string {
  try {
    return UTF8_DECODER.decode(bytes);
  } catch {
    throw new WireCodecError('invalidUtf8', `byte length ${bytes.byteLength}`);
  }
}

/** Decodes an `OptRawStr` payload (`[0]` -> `null`, `[1, utf8...]` -> `string`). */
export function decodeOptRawStr(bytes: Uint8Array): string | null {
  if (bytes.byteLength === 0) {
    throw new WireCodecError('truncated', 'empty OptRawStr payload');
  }
  const tag = bytes[0]!;
  if (tag === 0) {
    if (bytes.byteLength !== 1) {
      throw new WireCodecError('trailingBytes', `${bytes.byteLength - 1}`);
    }
    return null;
  }
  if (tag !== 1) {
    throw new WireCodecError('badBool', `${tag}`);
  }
  return decodeRawStr(bytes.subarray(1));
}

/** Decodes an `OptRawBytes` payload (`[0]` -> `null`, `[1, bytes...]` -> `Uint8Array`). */
export function decodeOptRawBytes(bytes: Uint8Array): Uint8Array | null {
  if (bytes.byteLength === 0) {
    throw new WireCodecError('truncated', 'empty OptRawBytes payload');
  }
  const tag = bytes[0]!;
  if (tag === 0) {
    if (bytes.byteLength !== 1) {
      throw new WireCodecError('trailingBytes', `${bytes.byteLength - 1}`);
    }
    return null;
  }
  if (tag !== 1) {
    throw new WireCodecError('badBool', `${tag}`);
  }
  return bytes.subarray(1);
}

/** Encodes an `OptRawStr` payload (`[0]` or `[1, strict-utf8...]`) in a single allocation. */
export function encodeOptRawStr(value: string | null): Uint8Array {
  if (value === null) return OPT_NONE_BYTES;
  requireWellFormed(value);
  const byteLen = utf8ByteLen(value);
  const out = new Uint8Array(1 + byteLen);
  out[0] = 1;
  encodeUtf8Into(value, out, 1);
  return out;
}

/** A bytes argument as `Uint8Array`: the same view for bytes, one strict UTF-8 encode for a string. */
export function toWireBytes(data: Uint8Array | string): Uint8Array {
  return typeof data === 'string' ? encodeUtf8Strict(data) : data;
}

/** Encodes an `OptRawBytes` payload (`[0]` or `[1, bytes...]`); a string is encoded as strict UTF-8. */
export function encodeOptRawBytes(value: Uint8Array | string | null): Uint8Array {
  if (value === null || typeof value === 'string') return encodeOptRawStr(value);
  const out = new Uint8Array(1 + value.byteLength);
  out[0] = 1;
  out.set(value, 1);
  return out;
}
