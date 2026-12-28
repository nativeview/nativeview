/**
 * Uniform 64-byte `NvEvent` batch builder, `NV0V` v2 binary wire codec, and ingress-validated
 * zero-copy reader (byte-identical to Rust `packages/core/abi/src/event/{mod,buf,validated,wire}.rs`).
 *
 * Every 64-bit field (`timestamp`, `table`, `payloadU64`) stays exact via `Key64` `(lo, hi)` halves
 * (never rounded through `Number`). Strings reject lone surrogates on write and are validated
 * in-place on ingress without decoding.
 */
import {
  NV_EVENT_BATCH_LAYOUT, NV_EVENT_FLAG_BUTTON_MASK, NV_EVENT_FLAG_BUTTON_SHIFT, NV_EVENT_FLAG_CAPTURE,
  NV_EVENT_FLAG_COMPOSING, NV_EVENT_FLAG_CUSTOM_NAMED, NV_EVENT_FLAG_INLINE_KEY_UTF8, NV_EVENT_FLAG_KEY_SPLIT_BYTES,
  NV_EVENT_FLAG_MOD_ALT, NV_EVENT_FLAG_MOD_CTRL, NV_EVENT_FLAG_MOD_META, NV_EVENT_FLAG_MOD_REPEAT,
  NV_EVENT_FLAG_MOD_SHIFT, NV_EVENT_FLAG_NO_BUBBLE, NV_EVENT_FLAG_POINTER_EXT, NV_EVENT_FLAG_RAW_POINTER, NV_EVENT_FLAG_SCRUB,
  NV_EVENT_FLAG_TARGET_LOCAL_NORM, NV_EVENT_FLAG_UTF8_BYTES, NV_EVENT_INLINE_KEY_CAP, NV_PASTE_FILE_HEADER_BYTES,
  NV_PASTE_FLAG_HAS_FILES, NV_PASTE_FLAG_HAS_HTML, NV_PASTE_FLAG_HAS_TEXT, NV_PASTE_FLAG_TRUNCATED,
  NV_PASTE_HEADER_BYTES, NV_PASTE_MAX_FILES, NV_PASTE_MAX_PAYLOAD_BYTES, NV_PASTE_WIRE_MAGIC, NV_POINTER_EXT_SIZE,
  NV_POINTER_PRIMARY_BIT, NV_POINTER_TYPE_SHIFT, NV_TRACKPAD_PHASE, NV_VISIBILITY_FLAG_INITIAL, NV_VISIBILITY_FLAG_VISIBLE,
  NV_EVENT_LAYOUT, NV_EVENT_SIZE,
  NV_INTERACTION_EVENT, NV_LAYOUT_EVENT, NV_SCROLL_EVENT, NV_TABLE_CUSTOM, NV_TABLE_INTERACTION, NV_TABLE_LAYOUT,
  NV_TABLE_SCROLL, RAW_EVENT_BYTES_LAYOUT,
} from '../generated/nv_abi.generated.ts';
import type { NvInteractionEvent, NvTrackpadPhase } from '../generated/nv_abi.generated.ts';
import { Key64 } from '../codec/key64.ts';
import { f32FromBits, f64FromBits, isIntIn } from '../scene/table_reader.ts';
import { UTF8_DECODER, encodeUtf8Into, isValidUtf8, requireWellFormed, utf8ByteLen } from '../codec/utf8.ts';
import { EventError, canonicalHandle, isTrackpadKind, validateGestureEvent, validatePasteAndVisibilityEvent, validatePointerEvent } from './ingress.ts';

export { EventError } from './ingress.ts';
export type { EventErrorKind } from './ingress.ts';

/** One file or image entry carried inside `EventBatchBuilder.pushPaste`. */
export interface PasteFileInput { name: string; mime: string; bytes: Uint8Array; }

/** The `NvPointerExt` record: pressure `[0, 1]`, tangential pressure `[-1, 1]`, tilt `[-90, 90]` deg, twist `[0, 359]`, contact size (logical px). */
export interface PointerExt {
  pressure: number;
  tangentialPressure: number;
  tiltX: number;
  tiltY: number;
  twist: number;
  width: number;
  height: number;
}

/** Flags only the pointer builders set (norm, raw, extension, scrub). */
const POINTER_BUILDER_BITS = NV_EVENT_FLAG_TARGET_LOCAL_NORM | NV_EVENT_FLAG_RAW_POINTER | NV_EVENT_FLAG_POINTER_EXT | NV_EVENT_FLAG_SCRUB;

/** `payload[3]`: `buttons | type << 16 | isPrimary << 24`. */
function pointerWord3(buttons: number, pointerType: number, isPrimary: boolean): number {
  return ((buttons & 0xffff) | ((pointerType & 0xff) << NV_POINTER_TYPE_SHIFT) | (isPrimary ? NV_POINTER_PRIMARY_BIT : 0)) >>> 0;
}

/** Clamps a finite scalar into `[lo, hi]`, mapping non-finite values to `0`. */
function clampExt(x: number, lo: number, hi: number): number {
  return Number.isFinite(x) ? Math.min(hi, Math.max(lo, x)) : 0;
}

/** Writes `ext`'s 32 little-endian bytes (`coalesced_count = 0`) directly into `view` at `off`. */
function writePointerExt(view: DataView, off: number, ext: PointerExt): void {
  view.setFloat32(off, clampExt(ext.pressure, 0, 1), true);
  view.setFloat32(off + 4, clampExt(ext.tangentialPressure, -1, 1), true);
  view.setFloat32(off + 8, clampExt(ext.tiltX, -90, 90), true);
  view.setFloat32(off + 12, clampExt(ext.tiltY, -90, 90), true);
  view.setFloat32(off + 16, clampExt(ext.twist, 0, 359), true);
  view.setFloat32(off + 20, clampExt(ext.width, 0, 3.4e38), true);
  view.setFloat32(off + 24, clampExt(ext.height, 0, 3.4e38), true);
  view.setUint32(off + 28, 0, true);
}

/** Little-endian `"NV0V"` magic word for binary event batch frames. */
export const NV_EVENT_WIRE_MAGIC = 0x5630_564e;
/** Wire format version for uniform 64-byte `NvEvent` batches (`NV0V` v2). */
export const NV_EVENT_WIRE_VERSION = 2;
/** Fixed wire header size (`magic[4] + version:u16 + count:u32 + bytes_len:u32`). */
export const NV_EVENT_WIRE_HEADER_SIZE = 14;
/** Combined keyboard/pointer modifier bitmask (`bits 0..=4`). */
export const NV_EVENT_FLAG_MOD_MASK = 0x1f;

const INTERNAL_FRAMING_MASK =
  NV_EVENT_FLAG_UTF8_BYTES | NV_EVENT_FLAG_INLINE_KEY_UTF8 | NV_EVENT_FLAG_CUSTOM_NAMED | NV_EVENT_FLAG_KEY_SPLIT_BYTES;
const NON_TEXT_FRAMING_MASK =
  NV_EVENT_FLAG_INLINE_KEY_UTF8 | NV_EVENT_FLAG_KEY_SPLIT_BYTES | NV_EVENT_FLAG_CUSTOM_NAMED;

const EV = NV_EVENT_LAYOUT;
const RB = RAW_EVENT_BYTES_LAYOUT;
const BATCH = NV_EVENT_BATCH_LAYOUT;
const INLINE_KEY_OFF = EV.payload + 8; // payload[2..6]
const F32_SCRATCH = new DataView(new ArrayBuffer(4));
const EMPTY_BYTES = new Uint8Array(0);
const ZERO_PAYLOAD: readonly [number, number, number, number, number, number] = [0, 0, 0, 0, 0, 0];

/** Builds keyboard/pointer modifier bits for `NvEvent::flags`. */
export function eventFlagsFromModifiers(meta: boolean, ctrl: boolean, shift: boolean, alt: boolean, repeat = false): number {
  return (
    (meta ? NV_EVENT_FLAG_MOD_META : 0) | (ctrl ? NV_EVENT_FLAG_MOD_CTRL : 0) |
    (shift ? NV_EVENT_FLAG_MOD_SHIFT : 0) | (alt ? NV_EVENT_FLAG_MOD_ALT : 0) | (repeat ? NV_EVENT_FLAG_MOD_REPEAT : 0)
  );
}

/** Sets pointer button index (`0..=7`) inside `NvEvent::flags`. */
export function eventFlagsWithPointerButton(flags: number, button: number): number {
  return ((flags & ~NV_EVENT_FLAG_BUTTON_MASK) | ((button & 0x07) << NV_EVENT_FLAG_BUTTON_SHIFT)) >>> 0;
}

function f32ToBits(v: number): number {
  F32_SCRATCH.setFloat32(0, v, true);
  return F32_SCRATCH.getUint32(0, true);
}

function validateOneEvent(index: number, events: Uint8Array, evView: DataView, arena: Uint8Array): void {
  const base = index * NV_EVENT_SIZE;
  const off = evView.getUint32(base + EV.bytes + RB.offset, true);
  const len = evView.getUint32(base + EV.bytes + RB.len, true);
  const end = off + len;
  if (end > arena.byteLength) {
    throw new EventError('spanOutOfBounds', `event ${index} span [${off}, +${len}) outside arena (${arena.byteLength})`);
  }
  const flags = evView.getUint32(base + EV.flags, true);
  const hasUtf8 = (flags & NV_EVENT_FLAG_UTF8_BYTES) !== 0;
  const hasInlineKey = (flags & NV_EVENT_FLAG_INLINE_KEY_UTF8) !== 0;
  const hasSplitKey = (flags & NV_EVENT_FLAG_KEY_SPLIT_BYTES) !== 0;
  const hasCustom = (flags & NV_EVENT_FLAG_CUSTOM_NAMED) !== 0;
  const hasTargetNorm = (flags & NV_EVENT_FLAG_TARGET_LOCAL_NORM) !== 0;
  if ((hasInlineKey && hasSplitKey) || (hasCustom && (hasInlineKey || hasSplitKey)) || (hasTargetNorm && hasInlineKey)) {
    throw new EventError('conflictingFlags', `event ${index} flags 0x${flags.toString(16)}`);
  }
  if (hasTargetNorm) {
    const nx = f32FromBits(evView.getUint32(base + EV.payload + 16, true));
    const ny = f32FromBits(evView.getUint32(base + EV.payload + 20, true));
    if (!Number.isFinite(nx) || !Number.isFinite(ny)) {
      throw new EventError('invalidTargetLocalNorm', `event ${index} non-finite norm`);
    }
  }
  validatePointerEvent(index, base, evView, flags, arena, off, len);
  validateGestureEvent(index, base, evView, flags, arena, off, len);
  validatePasteAndVisibilityEvent(index, base, evView, flags, arena, off, len);
  if (hasUtf8 && !isValidUtf8(arena, off, end)) throw new EventError('invalidUtf8', `event ${index} bytes`);
  if (hasInlineKey) {
    const klen = evView.getUint32(base + EV.payload + 4, true);
    if (klen > NV_EVENT_INLINE_KEY_CAP) throw new EventError('invalidInlineKeyLen', `event ${index} inline key len ${klen}`);
    if (!isValidUtf8(events, base + INLINE_KEY_OFF, base + INLINE_KEY_OFF + klen)) {
      throw new EventError('invalidUtf8', `event ${index} inline key`);
    }
  }
  if (hasSplitKey) {
    const klen = evView.getUint32(base + EV.payload + 4, true);
    if (klen > len) throw new EventError('invalidSplitKeyLen', `event ${index} split key len ${klen} > ${len}`);
    if (hasUtf8) {
      if (klen < len && (arena[off + klen]! & 0xc0) === 0x80) {
        throw new EventError('invalidUtf8', `event ${index} split key cuts a UTF-8 code point`);
      }
    } else if (!isValidUtf8(arena, off, off + klen) || !isValidUtf8(arena, off + klen, end)) {
      throw new EventError('invalidUtf8', `event ${index} split key/code`);
    }
  }
  if (hasCustom) {
    const nlen = evView.getUint32(base + EV.payload, true);
    if (nlen > len) throw new EventError('invalidCustomNameLen', `event ${index} custom name len ${nlen} > ${len}`);
    if (!isValidUtf8(arena, off, off + nlen)) throw new EventError('invalidUtf8', `event ${index} custom name`);
  }
}

/** One ingress-validated 64-byte `NvEvent` borrowing its companion slice from `EventBatchReader`. */
export class EventView {
  private readonly events: Uint8Array;
  private readonly view: DataView;
  private readonly base: number;
  private readonly arena: Uint8Array;

  /** @internal */
  constructor(events: Uint8Array, view: DataView, base: number, arena: Uint8Array) {
    this.events = events;
    this.view = view;
    this.base = base;
    this.arena = arena;
  }

  get timestamp(): Key64 {
    return new Key64(this.view.getUint32(this.base + EV.timestamp, true), this.view.getUint32(this.base + EV.timestamp + 4, true));
  }
  get table(): Key64 {
    return new Key64(this.view.getUint32(this.base + EV.table, true), this.view.getUint32(this.base + EV.table + 4, true));
  }
  get surface(): number { return canonicalHandle(this.view.getUint32(this.base + EV.surface, true)); }
  get node(): number { return canonicalHandle(this.view.getUint32(this.base + EV.node, true)); }
  get event(): number { return this.view.getUint32(this.base + EV.event, true); }
  get flags(): number { return this.view.getUint32(this.base + EV.flags, true); }

  payloadU32(idx: number): number {
    if (!isIntIn(idx, 0, 5)) throw new RangeError(`payload index ${idx} outside 0..=5`);
    return this.view.getUint32(this.base + EV.payload + idx * 4, true);
  }
  payloadF32(idx: number): number { return f32FromBits(this.payloadU32(idx)); }
  payloadU64(idx: number): Key64 {
    if (!isIntIn(idx, 0, 4)) throw new RangeError(`payload u64 index ${idx} outside 0..=4`);
    return new Key64(this.payloadU32(idx), this.payloadU32(idx + 1));
  }
  payloadF64(idx: number): number {
    if (!isIntIn(idx, 0, 4)) throw new RangeError(`payload f64 index ${idx} outside 0..=4`);
    return f64FromBits(this.payloadU32(idx), this.payloadU32(idx + 1));
  }

  get x(): number { return this.payloadF32(0); }
  get y(): number { return this.payloadF32(1); }
  get deltaX(): number { return this.payloadF32(0); }
  get deltaY(): number { return this.payloadF32(1); }
  get width(): number { return this.payloadF32(2); }
  get height(): number { return this.payloadF32(3); }
  get pointerId(): number { return this.payloadU32(2); }
  get pointerButtons(): number { return this.payloadU32(3) & 0xffff; }
  get pointerType(): number { return (this.payloadU32(3) >>> NV_POINTER_TYPE_SHIFT) & 0xff; }
  /** W3C `isPrimary` (`payload[3]` bit 24). */
  get isPrimary(): boolean { return (this.payloadU32(3) & NV_POINTER_PRIMARY_BIT) !== 0; }
  /** An untargeted host sample the core resolves (`RAW_POINTER`). */
  get isRawPointer(): boolean { return (this.flags & NV_EVENT_FLAG_RAW_POINTER) !== 0; }
  /** The `NvPointerExt` record (`POINTER_EXT`), or `null`. */
  pointerExt(): PointerExt | null {
    const b = this.bytes();
    if ((this.flags & NV_EVENT_FLAG_POINTER_EXT) === 0 || b.byteLength < NV_POINTER_EXT_SIZE) return null;
    const v = new DataView(b.buffer, b.byteOffset, NV_POINTER_EXT_SIZE);
    const f = (o: number): number => v.getFloat32(o, true);
    return { pressure: f(0), tangentialPressure: f(4), tiltX: f(8), tiltY: f(12), twist: f(16), width: f(20), height: f(24) };
  }
  get keyCode(): number { return this.payloadU32(0); }

  get meta(): boolean { return (this.flags & NV_EVENT_FLAG_MOD_META) !== 0; }
  get ctrl(): boolean { return (this.flags & NV_EVENT_FLAG_MOD_CTRL) !== 0; }
  get shift(): boolean { return (this.flags & NV_EVENT_FLAG_MOD_SHIFT) !== 0; }
  get alt(): boolean { return (this.flags & NV_EVENT_FLAG_MOD_ALT) !== 0; }
  get repeat(): boolean { return (this.flags & NV_EVENT_FLAG_MOD_REPEAT) !== 0; }
  get hasPrimaryModifier(): boolean { return this.meta || this.ctrl; }
  get pointerButton(): number { return (this.flags & NV_EVENT_FLAG_BUTTON_MASK) >>> NV_EVENT_FLAG_BUTTON_SHIFT; }
  get isCapture(): boolean { return (this.flags & NV_EVENT_FLAG_CAPTURE) !== 0; }
  get isComposing(): boolean { return (this.flags & NV_EVENT_FLAG_COMPOSING) !== 0; }
  get bubbles(): boolean { return (this.flags & NV_EVENT_FLAG_NO_BUBBLE) === 0; }
  get isCustom(): boolean { return this.table.equals(NV_TABLE_CUSTOM) && (this.flags & NV_EVENT_FLAG_CUSTOM_NAMED) !== 0; }

  /** Zero-copy view of this event's companion byte slice in the batch arena. */
  bytes(): Uint8Array {
    const off = this.view.getUint32(this.base + EV.bytes + RB.offset, true);
    const len = this.view.getUint32(this.base + EV.bytes + RB.len, true);
    return this.arena.subarray(off, off + len);
  }

  /** Pre-validated UTF-8 text payload (`""` when not a plain `UTF8_BYTES` event). */
  text(): string {
    const f = this.flags;
    return (f & NV_EVENT_FLAG_UTF8_BYTES) !== 0 && (f & NON_TEXT_FRAMING_MASK) === 0
      ? UTF8_DECODER.decode(this.bytes())
      : '';
  }

  /** W3C key string (`<= 16 B` inline fast path or `KEY_SPLIT_BYTES` arena). */
  key(): string {
    const f = this.flags;
    if ((f & NV_EVENT_FLAG_INLINE_KEY_UTF8) !== 0) {
      return UTF8_DECODER.decode(this.events.subarray(this.base + INLINE_KEY_OFF, this.base + INLINE_KEY_OFF + this.payloadU32(1)));
    }
    if ((f & NV_EVENT_FLAG_KEY_SPLIT_BYTES) !== 0) return UTF8_DECODER.decode(this.bytes().subarray(0, this.payloadU32(1)));
    return '';
  }

  /** Physical key code string. */
  code(): string {
    const f = this.flags;
    if ((f & NV_EVENT_FLAG_INLINE_KEY_UTF8) !== 0 && (f & NV_EVENT_FLAG_UTF8_BYTES) !== 0) return UTF8_DECODER.decode(this.bytes());
    if ((f & NV_EVENT_FLAG_KEY_SPLIT_BYTES) !== 0) return UTF8_DECODER.decode(this.bytes().subarray(this.payloadU32(1)));
    return '';
  }

  /** Custom event name (`NV_TABLE_CUSTOM` + `CUSTOM_NAMED`). */
  customName(): string {
    return (this.flags & NV_EVENT_FLAG_CUSTOM_NAMED) !== 0 ? UTF8_DECODER.decode(this.bytes().subarray(0, this.payloadU32(0))) : '';
  }

  /** Raw custom event payload bytes following the name prefix. */
  customData(): Uint8Array {
    return (this.flags & NV_EVENT_FLAG_CUSTOM_NAMED) !== 0 ? this.bytes().subarray(this.payloadU32(0)) : this.bytes();
  }
}

/** Ingress-validated zero-copy view over a uniform 64-byte `NvEvent` batch + companion byte arena. */
export class EventBatchReader {
  readonly length: number;
  readonly eventsBytes: Uint8Array;
  readonly arenaBytes: Uint8Array;
  private readonly view: DataView;

  private constructor(eventsBytes: Uint8Array, arenaBytes: Uint8Array, count: number) {
    this.eventsBytes = eventsBytes;
    this.arenaBytes = arenaBytes;
    this.length = count;
    this.view = new DataView(eventsBytes.buffer, eventsBytes.byteOffset, eventsBytes.byteLength);
  }

  /** @internal O(1) sealed view used by `EventBatchBuilder`. */
  static fromSealed(eventsBytes: Uint8Array, arenaBytes: Uint8Array, count: number): EventBatchReader {
    return new EventBatchReader(eventsBytes, arenaBytes, count);
  }

  /** Validates `(eventsBytes, arenaBytes)` in a single linear pass. */
  static validate(eventsBytes: Uint8Array, arenaBytes: Uint8Array): EventBatchReader {
    if (eventsBytes.byteLength % NV_EVENT_SIZE !== 0) {
      throw new EventError('truncated', `events length ${eventsBytes.byteLength} not a multiple of ${NV_EVENT_SIZE}`);
    }
    const count = eventsBytes.byteLength / NV_EVENT_SIZE;
    const view = new DataView(eventsBytes.buffer, eventsBytes.byteOffset, eventsBytes.byteLength);
    for (let i = 0; i < count; i++) validateOneEvent(i, eventsBytes, view, arenaBytes);
    return new EventBatchReader(eventsBytes, arenaBytes, count);
  }

  /** Decodes and validates an `NV0V` v2 binary wire frame (zero-copy subarrays into `raw`). */
  static decodeWire(raw: Uint8Array): EventBatchReader {
    if (raw.byteLength < NV_EVENT_WIRE_HEADER_SIZE) {
      throw new EventError('truncated', `header needs ${NV_EVENT_WIRE_HEADER_SIZE} bytes, have ${raw.byteLength}`);
    }
    const hdr = new DataView(raw.buffer, raw.byteOffset, NV_EVENT_WIRE_HEADER_SIZE);
    const magic = hdr.getUint32(0, true);
    if (magic !== NV_EVENT_WIRE_MAGIC) throw new EventError('invalidMagic', `got 0x${magic.toString(16)}`);
    const version = hdr.getUint16(4, true);
    if (version !== NV_EVENT_WIRE_VERSION) throw new EventError('unsupportedVersion', `version ${version} (expected ${NV_EVENT_WIRE_VERSION})`);
    const count = hdr.getUint32(6, true);
    const bytesLen = hdr.getUint32(10, true);
    const evBytes = count * NV_EVENT_SIZE;
    const expected = NV_EVENT_WIRE_HEADER_SIZE + evBytes + bytesLen;
    if (raw.byteLength < expected) throw new EventError('truncated', `need ${expected} bytes, have ${raw.byteLength}`);
    if (raw.byteLength > expected) throw new EventError('trailingBytes', `${raw.byteLength - expected} trailing bytes`);
    return EventBatchReader.validate(
      raw.subarray(NV_EVENT_WIRE_HEADER_SIZE, NV_EVENT_WIRE_HEADER_SIZE + evBytes),
      raw.subarray(NV_EVENT_WIRE_HEADER_SIZE + evBytes, expected),
    );
  }

  /** Reads and validates an `NvEventBatch` from wasm32 linear memory (zero copy). */
  static fromLinearMemory(memory: ArrayBuffer, batchPtr: number): EventBatchReader {
    if (!isIntIn(batchPtr, 0, memory.byteLength - BATCH.size)) {
      throw new EventError('truncated', `batch at ${batchPtr} outside memory (${memory.byteLength})`);
    }
    const mem = new DataView(memory);
    const evPtr = mem.getUint32(batchPtr + BATCH.events, true);
    const bytesPtr = mem.getUint32(batchPtr + BATCH.bytes, true);
    const count = mem.getUint32(batchPtr + BATCH.eventCount, true);
    const bytesLen = mem.getUint32(batchPtr + BATCH.bytesLen, true);
    const evBytes = count * NV_EVENT_SIZE;
    if (evBytes > 0 && (evPtr === 0 || evPtr + evBytes > memory.byteLength)) {
      throw new EventError('truncated', `events [${evPtr}, +${evBytes}) outside memory (${memory.byteLength})`);
    }
    if (bytesLen > 0 && (bytesPtr === 0 || bytesPtr + bytesLen > memory.byteLength)) {
      throw new EventError('truncated', `bytes [${bytesPtr}, +${bytesLen}) outside memory (${memory.byteLength})`);
    }
    return EventBatchReader.validate(
      evBytes === 0 ? EMPTY_BYTES : new Uint8Array(memory, evPtr, evBytes),
      bytesLen === 0 ? EMPTY_BYTES : new Uint8Array(memory, bytesPtr, bytesLen),
    );
  }

  get isEmpty(): boolean { return this.length === 0; }

  get(index: number): EventView {
    if (!isIntIn(index, 0, this.length - 1)) throw new RangeError(`event ${index} outside ${this.length}`);
    return new EventView(this.eventsBytes, this.view, index * NV_EVENT_SIZE, this.arenaBytes);
  }

  *[Symbol.iterator](): IterableIterator<EventView> {
    for (let i = 0; i < this.length; i++) yield new EventView(this.eventsBytes, this.view, i * NV_EVENT_SIZE, this.arenaBytes);
  }
}

/**
 * Reusable owned builder of uniform 64-byte `NvEvent` records + companion byte arena.
 * Seals all `EventBatchReader` invariants by construction; `clear()` keeps backing capacity.
 */
export class EventBatchBuilder {
  private evBuf: Uint8Array;
  private evView: DataView;
  private count = 0;
  private arenaBuf: Uint8Array;
  private arenaView: DataView;
  private arenaLen = 0;
  private readonly pasteFileLens = new Uint32Array(NV_PASTE_MAX_FILES * 3);

  constructor(eventCapacity = 8, byteCapacity = 128) {
    if (!(Number.isSafeInteger(eventCapacity) && eventCapacity >= 0 && Number.isSafeInteger(byteCapacity) && byteCapacity >= 0)) {
      throw new RangeError(`invalid capacities (${eventCapacity}, ${byteCapacity})`);
    }
    this.evBuf = new Uint8Array(Math.max(1, eventCapacity) * NV_EVENT_SIZE);
    this.evView = new DataView(this.evBuf.buffer);
    this.arenaBuf = new Uint8Array(Math.max(16, byteCapacity));
    this.arenaView = new DataView(this.arenaBuf.buffer);
  }

  get length(): number { return this.count; }
  get isEmpty(): boolean { return this.count === 0; }
  get bytesLen(): number { return this.arenaLen; }
  get eventsBytes(): Uint8Array { return this.evBuf.subarray(0, this.count * NV_EVENT_SIZE); }
  get arenaBytes(): Uint8Array { return this.arenaBuf.subarray(0, this.arenaLen); }

  clear(): void {
    this.count = 0;
    this.arenaLen = 0;
  }

  /** O(1) sealed zero-copy reader over the events built so far. */
  toReader(): EventBatchReader {
    return EventBatchReader.fromSealed(this.eventsBytes, this.arenaBytes, this.count);
  }

  /** Encodes the batch as a standalone little-endian `NV0V` v2 wire frame. */
  encodeWire(): Uint8Array {
    const evBytes = this.count * NV_EVENT_SIZE;
    const out = new Uint8Array(NV_EVENT_WIRE_HEADER_SIZE + evBytes + this.arenaLen);
    const hdr = new DataView(out.buffer);
    hdr.setUint32(0, NV_EVENT_WIRE_MAGIC, true);
    hdr.setUint16(4, NV_EVENT_WIRE_VERSION, true);
    hdr.setUint32(6, this.count >>> 0, true);
    hdr.setUint32(10, this.arenaLen >>> 0, true);
    out.set(this.eventsBytes, NV_EVENT_WIRE_HEADER_SIZE);
    out.set(this.arenaBytes, NV_EVENT_WIRE_HEADER_SIZE + evBytes);
    return out;
  }

  pushTableEvent(
    table: Key64, surface: number, node: number, timestamp: Key64, eventId: number, flags: number,
    payload: readonly [number, number, number, number, number, number] = ZERO_PAYLOAD, data: Uint8Array = EMPTY_BYTES,
  ): void {
    const len = data.byteLength;
    const off = this.reserveEventAndArena(len);
    if (len > 0) { this.arenaBuf.set(data, off); this.arenaLen = off + len; }
    this.writeRecord(table, surface, node, timestamp, eventId, (flags & ~INTERNAL_FRAMING_MASK) >>> 0, payload[0], payload[1], payload[2], payload[3], payload[4], payload[5], off, len);
  }

  pushEventText(
    table: Key64, surface: number, node: number, timestamp: Key64, eventId: number, flags: number,
    payload: readonly [number, number, number, number, number, number], text: string,
  ): void {
    requireWellFormed(text);
    const len = text.length === 0 ? 0 : utf8ByteLen(text);
    const off = this.reserveEventAndArena(len);
    if (len > 0) { encodeUtf8Into(text, this.arenaBuf, off); this.arenaLen = off + len; }
    this.writeRecord(table, surface, node, timestamp, eventId, ((flags & ~INTERNAL_FRAMING_MASK) | NV_EVENT_FLAG_UTF8_BYTES) >>> 0, payload[0], payload[1], payload[2], payload[3], payload[4], payload[5], off, len);
  }

  pushTableEventText(
    table: Key64, surface: number, node: number, timestamp: Key64, eventId: number, flags: number,
    payload: readonly [number, number, number, number, number, number] = ZERO_PAYLOAD, text = '',
  ): void {
    this.pushEventText(table, surface, node, timestamp, eventId, flags, payload, text);
  }

  pushPress(surface: number, node: number, timestamp: Key64, x: number, y: number): void { this.pushWords(NV_TABLE_INTERACTION, surface, node, timestamp, NV_INTERACTION_EVENT.PRESS, 0, f32ToBits(x), f32ToBits(y), 0, 0, 0, 0); }
  pushContextMenu(surface: number, node: number, timestamp: Key64, x: number, y: number): void { this.pushWords(NV_TABLE_INTERACTION, surface, node, timestamp, NV_INTERACTION_EVENT.CONTEXT_MENU, 0, f32ToBits(x), f32ToBits(y), 0, 0, 0, 0); }
  pushFocus(surface: number, node: number, timestamp: Key64): void { this.pushWords(NV_TABLE_INTERACTION, surface, node, timestamp, NV_INTERACTION_EVENT.FOCUS, 0, 0, 0, 0, 0, 0, 0); }
  pushBlur(surface: number, node: number, timestamp: Key64): void { this.pushWords(NV_TABLE_INTERACTION, surface, node, timestamp, NV_INTERACTION_EVENT.BLUR, 0, 0, 0, 0, 0, 0, 0); }

  pushKey(surface: number, node: number, timestamp: Key64, event: NvInteractionEvent, key: string, code: string, flags: number, keyCode: number): void {
    requireWellFormed(key);
    requireWellFormed(code);
    const keyLen = key.length === 0 ? 0 : utf8ByteLen(key);
    const codeLen = code.length === 0 ? 0 : utf8ByteLen(code);
    const baseFlags = (flags & ~INTERNAL_FRAMING_MASK) >>> 0;
    if (keyLen <= NV_EVENT_INLINE_KEY_CAP) {
      const f = (baseFlags | NV_EVENT_FLAG_INLINE_KEY_UTF8 | (codeLen > 0 ? NV_EVENT_FLAG_UTF8_BYTES : 0)) >>> 0;
      const off = this.reserveEventAndArena(codeLen);
      if (codeLen > 0) { encodeUtf8Into(code, this.arenaBuf, off); this.arenaLen = off + codeLen; }
      const base = this.writeRecord(NV_TABLE_INTERACTION, surface, node, timestamp, event, f, keyCode >>> 0, keyLen, 0, 0, 0, 0, off, codeLen);
      if (keyLen > 0) encodeUtf8Into(key, this.evBuf, base + INLINE_KEY_OFF);
    } else {
      const f = (baseFlags | NV_EVENT_FLAG_KEY_SPLIT_BYTES | NV_EVENT_FLAG_UTF8_BYTES) >>> 0;
      const total = keyLen + codeLen;
      const off = this.reserveEventAndArena(total);
      encodeUtf8Into(key, this.arenaBuf, off);
      if (codeLen > 0) encodeUtf8Into(code, this.arenaBuf, off + keyLen);
      this.arenaLen = off + total;
      this.writeRecord(NV_TABLE_INTERACTION, surface, node, timestamp, event, f, keyCode >>> 0, keyLen, 0, 0, 0, 0, off, total);
    }
  }

  pushKeyDown(surface: number, node: number, timestamp: Key64, key: string, code: string, flags: number, keyCode: number): void { this.pushKey(surface, node, timestamp, NV_INTERACTION_EVENT.KEY_DOWN, key, code, flags, keyCode); }
  pushKeyUp(surface: number, node: number, timestamp: Key64, key: string, code: string, flags: number, keyCode: number): void { this.pushKey(surface, node, timestamp, NV_INTERACTION_EVENT.KEY_UP, key, code, flags, keyCode); }
  pushPointer(surface: number, node: number, timestamp: Key64, event: NvInteractionEvent, x: number, y: number, pointerId: number, flags: number, buttons = 0, pointerType = 0, isPrimary = false): void {
    this.pushWords(NV_TABLE_INTERACTION, surface, node, timestamp, event, (flags & ~POINTER_BUILDER_BITS & ~INTERNAL_FRAMING_MASK) >>> 0, f32ToBits(x), f32ToBits(y), pointerId >>> 0, pointerWord3(buttons, pointerType, isPrimary), 0, 0);
  }
  pushPointerRaw(surface: number, timestamp: Key64, event: NvInteractionEvent, x: number, y: number, pointerId: number, flags: number, buttons = 0, pointerType = 0, ext: PointerExt | null = null): void {
    const f = (((flags & ~POINTER_BUILDER_BITS) | NV_EVENT_FLAG_RAW_POINTER | (ext ? NV_EVENT_FLAG_POINTER_EXT : 0)) & ~INTERNAL_FRAMING_MASK) >>> 0;
    const len = ext ? NV_POINTER_EXT_SIZE : 0;
    const off = this.reserveEventAndArena(len);
    if (ext) { writePointerExt(this.arenaView, off, ext); this.arenaLen = off + NV_POINTER_EXT_SIZE; }
    this.writeRecord(NV_TABLE_INTERACTION, surface, 0, timestamp, event, f, f32ToBits(x), f32ToBits(y), pointerId >>> 0, pointerWord3(buttons, pointerType, false), 0, 0, off, len);
  }
  pushTrackpadRaw(surface: number, timestamp: Key64, event: NvInteractionEvent, x: number, y: number, delta: number, phase: NvTrackpadPhase, flags = 0): boolean {
    const fx = Math.fround(x), fy = Math.fround(y), fd = Math.fround(delta);
    if (!isTrackpadKind(event) || !Number.isFinite(fx) || !Number.isFinite(fy) || !Number.isFinite(fd)
      || (event === NV_INTERACTION_EVENT.MAGNIFY && !(fd > 0)) || !isIntIn(phase, 0, NV_TRACKPAD_PHASE.CANCELLED)) return false;
    const f = ((flags & NV_EVENT_FLAG_MOD_MASK) | NV_EVENT_FLAG_RAW_POINTER) >>> 0;
    this.pushWords(NV_TABLE_INTERACTION, surface, 0, timestamp, event, f, f32ToBits(x), f32ToBits(y), f32ToBits(delta), phase, 0, 0);
    return true;
  }
  pushMagnifyRaw(surface: number, timestamp: Key64, x: number, y: number, scale: number, phase: NvTrackpadPhase, flags = 0): boolean { return this.pushTrackpadRaw(surface, timestamp, NV_INTERACTION_EVENT.MAGNIFY, x, y, scale, phase, flags); }
  pushRotateRaw(surface: number, timestamp: Key64, x: number, y: number, radians: number, phase: NvTrackpadPhase, flags = 0): boolean { return this.pushTrackpadRaw(surface, timestamp, NV_INTERACTION_EVENT.ROTATE, x, y, radians, phase, flags); }
  pushWheel(surface: number, node: number, timestamp: Key64, deltaX: number, deltaY: number, flags: number): void { this.pushWords(NV_TABLE_INTERACTION, surface, node, timestamp, NV_INTERACTION_EVENT.WHEEL, (flags & ~INTERNAL_FRAMING_MASK) >>> 0, f32ToBits(deltaX), f32ToBits(deltaY), 0, 0, 0, 0); }
  pushScroll(surface: number, node: number, timestamp: Key64, x: number, y: number, contentWidth: number, contentHeight: number): void { this.pushWords(NV_TABLE_SCROLL, surface, node, timestamp, NV_SCROLL_EVENT.SCROLL, 0, f32ToBits(x), f32ToBits(y), f32ToBits(contentWidth), f32ToBits(contentHeight), 0, 0); }
  pushScrollSnap(surface: number, node: number, timestamp: Key64, x: number, y: number, contentWidth: number, contentHeight: number): void { this.pushWords(NV_TABLE_SCROLL, surface, node, timestamp, NV_SCROLL_EVENT.SNAP, 0, f32ToBits(x), f32ToBits(y), f32ToBits(contentWidth), f32ToBits(contentHeight), 0, 0); }
  pushScrollPrepare(surface: number, node: number, timestamp: Key64, x: number, y: number, width: number, height: number): void { this.pushWords(NV_TABLE_SCROLL, surface, node, timestamp, NV_SCROLL_EVENT.PREPARE, 0, f32ToBits(x), f32ToBits(y), f32ToBits(width), f32ToBits(height), 0, 0); }
  pushLayout(surface: number, node: number, timestamp: Key64, x: number, y: number, width: number, height: number): void { this.pushWords(NV_TABLE_LAYOUT, surface, node, timestamp, NV_LAYOUT_EVENT.LAYOUT, 0, f32ToBits(x), f32ToBits(y), f32ToBits(width), f32ToBits(height), 0, 0); }
  pushResize(surface: number, node: number, timestamp: Key64, width: number, height: number): void { this.pushWords(NV_TABLE_LAYOUT, surface, node, timestamp, NV_LAYOUT_EVENT.RESIZE, 0, 0, 0, f32ToBits(width), f32ToBits(height), 0, 0); }
  pushVisibility(surface: number, node: number, timestamp: Key64, visible: boolean, ratio: number, width: number, height: number, initial = false): void {
    const vf = (visible ? NV_VISIBILITY_FLAG_VISIBLE : 0) | (initial ? NV_VISIBILITY_FLAG_INITIAL : 0);
    const rf = Math.fround(ratio), wf = Math.fround(width), hf = Math.fround(height);
    const r = Number.isFinite(rf) ? Math.min(1, Math.max(0, rf)) : 0;
    const w = Number.isFinite(wf) && wf > 0 ? wf : 0, h = Number.isFinite(hf) && hf > 0 ? hf : 0;
    this.pushWords(NV_TABLE_LAYOUT, surface, node, timestamp, NV_LAYOUT_EVENT.VISIBILITY, 0, vf, f32ToBits(r), f32ToBits(w), f32ToBits(h), 0, 0);
  }
  pushPaste(
    surface: number, node: number, timestamp: Key64, text: string | null = null, html: string | null = null,
    files: readonly PasteFileInput[] = [], truncated = false, flags = 0,
  ): void {
    if (text !== null) requireWellFormed(text);
    if (html !== null) requireWellFormed(html);
    const tLen = text ? utf8ByteLen(text) : 0, hLen = html ? utf8ByteLen(html) : 0;
    let total = NV_PASTE_HEADER_BYTES + tLen + hLen, kept = 0, isTrunc = truncated;
    if (total > NV_PASTE_MAX_PAYLOAD_BYTES) throw new EventError('overflow', 'paste payload exceeds cap');
    const flens = this.pasteFileLens;
    for (let i = 0; i < files.length; i++) {
      if (kept >= NV_PASTE_MAX_FILES) { isTrunc = true; break; }
      const fi = files[i]!;
      requireWellFormed(fi.name); requireWellFormed(fi.mime);
      const nl = fi.name.length ? utf8ByteLen(fi.name) : 0, ml = fi.mime.length ? utf8ByteLen(fi.mime) : 0, dl = fi.bytes.byteLength;
      const need = NV_PASTE_FILE_HEADER_BYTES + nl + ml + dl;
      if (need > NV_PASTE_MAX_PAYLOAD_BYTES - total) { isTrunc = true; break; }
      total += need;
      const base = kept * 3;
      flens[base] = nl; flens[base + 1] = ml; flens[base + 2] = dl;
      kept++;
    }
    const pf = (text !== null ? NV_PASTE_FLAG_HAS_TEXT : 0) | (html !== null ? NV_PASTE_FLAG_HAS_HTML : 0)
      | (kept > 0 ? NV_PASTE_FLAG_HAS_FILES : 0) | (isTrunc ? NV_PASTE_FLAG_TRUNCATED : 0);
    const f = ((flags & ~POINTER_BUILDER_BITS) & ~INTERNAL_FRAMING_MASK) >>> 0;
    if (tLen === 0 && hLen === 0 && kept === 0) {
      this.pushWords(NV_TABLE_INTERACTION, surface, node, timestamp, NV_INTERACTION_EVENT.PASTE, f, pf, 0, 0, 0, 0, 0);
      return;
    }
    const off = this.reserveEventAndArena(total);
    let p = off;
    this.arenaView.setUint32(p, NV_PASTE_WIRE_MAGIC, true); this.arenaView.setUint32(p + 4, tLen, true);
    this.arenaView.setUint32(p + 8, hLen, true); this.arenaView.setUint32(p + 12, kept, true);
    p += NV_PASTE_HEADER_BYTES;
    if (tLen > 0) { encodeUtf8Into(text!, this.arenaBuf, p); p += tLen; }
    if (hLen > 0) { encodeUtf8Into(html!, this.arenaBuf, p); p += hLen; }
    for (let i = 0; i < kept; i++) {
      const fi = files[i]!, nl = flens[i * 3]!, ml = flens[i * 3 + 1]!, dl = flens[i * 3 + 2]!;
      this.arenaView.setUint32(p, nl, true); this.arenaView.setUint32(p + 4, ml, true); this.arenaView.setUint32(p + 8, dl, true);
      p += NV_PASTE_FILE_HEADER_BYTES;
      if (nl > 0) { encodeUtf8Into(fi.name, this.arenaBuf, p); p += nl; }
      if (ml > 0) { encodeUtf8Into(fi.mime, this.arenaBuf, p); p += ml; }
      if (dl > 0) { this.arenaBuf.set(fi.bytes, p); p += dl; }
    }
    this.arenaLen = off + total;
    this.writeRecord(NV_TABLE_INTERACTION, surface, node, timestamp, NV_INTERACTION_EVENT.PASTE, f, pf, kept, tLen, hLen, 0, 0, off, total);
  }
  pushCustom(surface: number, node: number, timestamp: Key64, name: string, data: Uint8Array = EMPTY_BYTES, flags = 0): void {
    requireWellFormed(name);
    const nameLen = name.length === 0 ? 0 : utf8ByteLen(name);
    const dataLen = data.byteLength;
    const total = nameLen + dataLen;
    const off = this.reserveEventAndArena(total);
    if (nameLen > 0) encodeUtf8Into(name, this.arenaBuf, off);
    if (dataLen > 0) this.arenaBuf.set(data, off + nameLen);
    if (total > 0) this.arenaLen = off + total;
    const f = ((flags & ~INTERNAL_FRAMING_MASK) | NV_EVENT_FLAG_CUSTOM_NAMED) >>> 0;
    this.writeRecord(NV_TABLE_CUSTOM, surface, node, timestamp, 0, f, nameLen, 0, 0, 0, 0, 0, off, total);
  }

  private pushWords(
    table: Key64, surface: number, node: number, timestamp: Key64, eventId: number, flags: number,
    p0: number, p1: number, p2: number, p3: number, p4: number, p5: number,
  ): void {
    this.reserveEventAndArena(0);
    this.writeRecord(table, surface, node, timestamp, eventId, flags, p0, p1, p2, p3, p4, p5, 0, 0);
  }

  private reserveEventAndArena(totalBytes: number): number {
    if (this.count >= 0xffff_ffff) throw new EventError('overflow', 'event count exceeds u32');
    if (this.arenaLen + totalBytes > 0xffff_ffff) throw new EventError('overflow', 'event arena exceeds u32');
    this.ensureEvents(this.count + 1);
    if (totalBytes === 0) return 0;
    this.ensureArena(this.arenaLen + totalBytes);
    return this.arenaLen;
  }

  private writeRecord(
    table: Key64, surface: number, node: number, timestamp: Key64, eventId: number, flags: number,
    p0: number, p1: number, p2: number, p3: number, p4: number, p5: number,
    off: number, totalBytes: number,
  ): number {
    const base = this.count * NV_EVENT_SIZE;
    this.count += 1;
    const v = this.evView;
    v.setUint32(base + EV.timestamp, timestamp.lo, true);
    v.setUint32(base + EV.timestamp + 4, timestamp.hi, true);
    v.setUint32(base + EV.table, table.lo, true);
    v.setUint32(base + EV.table + 4, table.hi, true);
    v.setUint32(base + EV.surface, canonicalHandle(surface), true);
    v.setUint32(base + EV.node, canonicalHandle(node), true);
    v.setUint32(base + EV.event, eventId >>> 0, true);
    v.setUint32(base + EV.flags, flags >>> 0, true);
    v.setUint32(base + EV.payload, p0 >>> 0, true);
    v.setUint32(base + EV.payload + 4, p1 >>> 0, true);
    v.setUint32(base + EV.payload + 8, p2 >>> 0, true);
    v.setUint32(base + EV.payload + 12, p3 >>> 0, true);
    v.setUint32(base + EV.payload + 16, p4 >>> 0, true);
    v.setUint32(base + EV.payload + 20, p5 >>> 0, true);
    v.setUint32(base + EV.bytes + RB.offset, off >>> 0, true);
    v.setUint32(base + EV.bytes + RB.len, totalBytes >>> 0, true);
    return base;
  }

  private ensureEvents(need: number): void {
    const needBytes = need * NV_EVENT_SIZE;
    if (needBytes <= this.evBuf.byteLength) return;
    let next = this.evBuf.byteLength * 2;
    while (next < needBytes) next *= 2;
    const grown = new Uint8Array(next);
    grown.set(this.evBuf.subarray(0, this.count * NV_EVENT_SIZE));
    this.evBuf = grown;
    this.evView = new DataView(grown.buffer);
  }

  private ensureArena(need: number): void {
    if (need <= this.arenaBuf.byteLength) return;
    let next = this.arenaBuf.byteLength * 2;
    while (next < need) next *= 2;
    const grown = new Uint8Array(next);
    grown.set(this.arenaBuf.subarray(0, this.arenaLen));
    this.arenaBuf = grown;
    this.arenaView = new DataView(grown.buffer);
  }
}
