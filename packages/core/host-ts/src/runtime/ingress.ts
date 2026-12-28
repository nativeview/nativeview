/**
 * Ingress validation of pointer, trackpad (`Magnify` / `Rotate`) and `nv.gesture` events, byte-identical
 * to Rust `packages/core/abi/src/event/{pointer,gesture}.rs` (`validate_pointer_event`,
 * `validate_gesture_event`).
 */
import {
  NV_EVENT_FLAG_CUSTOM_NAMED, NV_EVENT_FLAG_INLINE_KEY_UTF8, NV_EVENT_FLAG_KEY_SPLIT_BYTES, NV_EVENT_FLAG_POINTER_EXT,
  NV_EVENT_FLAG_RAW_POINTER, NV_EVENT_FLAG_SCRUB, NV_EVENT_FLAG_TARGET_LOCAL_NORM, NV_EVENT_FLAG_UTF8_BYTES, NV_EVENT_LAYOUT, NV_GESTURE_EVENT,
  NV_GESTURE_MAX_TOUCHES, NV_GESTURE_PHASE, NV_GESTURE_PHASE_SHIFT, NV_GESTURE_TOUCH_PHASE, NV_GESTURE_TOUCH_SHIFT,
  NV_GESTURE_TOUCH_SIZE, NV_INTERACTION_EVENT, NV_LAYOUT_EVENT, NV_PAN_EXT_SIZE, NV_PASTE_FILE_HEADER_BYTES,
  NV_PASTE_FLAG_HAS_FILES, NV_PASTE_FLAG_HAS_HTML, NV_PASTE_FLAG_HAS_TEXT, NV_PASTE_FLAG_TRUNCATED, NV_PASTE_HEADER_BYTES,
  NV_PASTE_MAX_FILES, NV_PASTE_MAX_PAYLOAD_BYTES, NV_PASTE_WIRE_MAGIC, NV_POINTER_EXT_SIZE,
  NV_POINTER_MAX_COALESCED, NV_POINTER_RESERVED_MASK, NV_POINTER_SAMPLE_SIZE, NV_POINTER_TYPE_SHIFT,
  NV_POINTER_TYPE_TOUCH, NV_TABLE_GESTURE, NV_TABLE_INTERACTION, NV_TABLE_LAYOUT, NV_TRACKPAD_PHASE,
  NV_VISIBILITY_FLAG_INITIAL, NV_VISIBILITY_FLAG_VISIBLE,
} from '../generated/nv_abi.generated.ts';
import { NODE_INDEX_MASK, f32FromBits } from '../scene/table_reader.ts';
import { isValidUtf8 } from '../codec/utf8.ts';

const EV = NV_EVENT_LAYOUT;
const INTERNAL_FRAMING_MASK =
  NV_EVENT_FLAG_UTF8_BYTES | NV_EVENT_FLAG_INLINE_KEY_UTF8 | NV_EVENT_FLAG_CUSTOM_NAMED | NV_EVENT_FLAG_KEY_SPLIT_BYTES;
/** Byte framing a trackpad sample (and a `Custom` gesture's bytes) never carries. */
const GESTURE_FRAMING_MASK = INTERNAL_FRAMING_MASK | NV_EVENT_FLAG_TARGET_LOCAL_NORM | NV_EVENT_FLAG_POINTER_EXT;

export type EventErrorKind =
  | 'truncated' | 'invalidMagic' | 'unsupportedVersion' | 'trailingBytes' | 'spanOutOfBounds'
  | 'invalidUtf8' | 'invalidInlineKeyLen' | 'invalidSplitKeyLen' | 'invalidCustomNameLen' | 'conflictingFlags'
  | 'invalidTargetLocalNorm' | 'invalidPointer' | 'invalidPointerExt' | 'invalidTrackpad' | 'invalidGesture'
  | 'invalidPaste' | 'pastePayloadTooLarge' | 'invalidVisibility' | 'overflow';

export class EventError extends Error {
  readonly kind: EventErrorKind;
  constructor(kind: EventErrorKind, detail: string) {
    super(`${kind}: ${detail}`);
    this.name = 'EventError';
    this.kind = kind;
  }
}

export function canonicalHandle(raw: number): number {
  return (raw & NODE_INDEX_MASK) === 0 ? 0 : raw >>> 0;
}

function isPointerKind(ev: number): boolean {
  return (ev >= NV_INTERACTION_EVENT.POINTER_DOWN && ev <= NV_INTERACTION_EVENT.POINTER_LEAVE)
    || ev === NV_INTERACTION_EVENT.POINTER_CANCEL
    || ev === NV_INTERACTION_EVENT.GOT_POINTER_CAPTURE
    || ev === NV_INTERACTION_EVENT.LOST_POINTER_CAPTURE;
}

function isRawPointerKind(ev: number): boolean {
  return ev === NV_INTERACTION_EVENT.POINTER_DOWN || ev === NV_INTERACTION_EVENT.POINTER_MOVE
    || ev === NV_INTERACTION_EVENT.POINTER_UP || ev === NV_INTERACTION_EVENT.POINTER_LEAVE
    || ev === NV_INTERACTION_EVENT.POINTER_CANCEL;
}

function cmpU64(aLo: number, aHi: number, bLo: number, bHi: number): number {
  return aHi !== bHi ? (aHi < bHi ? -1 : 1) : (aLo === bLo ? 0 : (aLo < bLo ? -1 : 1));
}

export function validatePointerEvent(
  index: number, base: number, evView: DataView, flags: number, arena: Uint8Array, off: number, len: number,
): void {
  const isRaw = (flags & NV_EVENT_FLAG_RAW_POINTER) !== 0;
  const hasExt = (flags & NV_EVENT_FLAG_POINTER_EXT) !== 0;
  const isScrub = (flags & NV_EVENT_FLAG_SCRUB) !== 0;
  const tableLo = evView.getUint32(base + EV.table, true);
  const tableHi = evView.getUint32(base + EV.table + 4, true);
  const eventId = evView.getUint32(base + EV.event, true);
  const pointerKind = tableLo === NV_TABLE_INTERACTION.lo && tableHi === NV_TABLE_INTERACTION.hi && isPointerKind(eventId);
  if (!pointerKind) {
    // Raw trackpad samples are checked by `validateGestureEvent`.
    const trackpad = tableLo === NV_TABLE_INTERACTION.lo && tableHi === NV_TABLE_INTERACTION.hi && isTrackpadKind(eventId);
    if ((isRaw && !trackpad) || hasExt || isScrub) throw new EventError('invalidPointer', `event ${index} pointer flags on non-pointer event`);
    return;
  }
  const word3 = evView.getUint32(base + EV.payload + 12, true);
  const x = f32FromBits(evView.getUint32(base + EV.payload, true));
  const y = f32FromBits(evView.getUint32(base + EV.payload + 4, true));
  if ((word3 & NV_POINTER_RESERVED_MASK) !== 0 || ((word3 >>> NV_POINTER_TYPE_SHIFT) & 0xff) > NV_POINTER_TYPE_TOUCH
    || !Number.isFinite(x) || !Number.isFinite(y)) {
    throw new EventError('invalidPointer', `event ${index} malformed pointer payload`);
  }
  if (isRaw && (!isRawPointerKind(eventId) || canonicalHandle(evView.getUint32(base + EV.node, true)) !== 0)) {
    throw new EventError('invalidPointer', `event ${index} invalid raw pointer kind or non-null node`);
  }
  if (isScrub) {
    const twoTargets = evView.getUint32(base + EV.payload + 16, true) !== 0 && canonicalHandle(evView.getUint32(base + EV.node, true)) !== 0;
    if (isRaw || hasExt || twoTargets || !isRawPointerKind(eventId) || eventId === NV_INTERACTION_EVENT.POINTER_LEAVE) {
      throw new EventError('invalidPointer', `event ${index} malformed scrub sample`);
    }
  }
  if (!hasExt) return;
  if ((flags & INTERNAL_FRAMING_MASK) !== 0 || len < NV_POINTER_EXT_SIZE) {
    throw new EventError('invalidPointerExt', `event ${index} malformed POINTER_EXT header`);
  }
  const v = new DataView(arena.buffer, arena.byteOffset + off, len);
  const pressure = v.getFloat32(0, true), tang = v.getFloat32(4, true);
  const tiltX = v.getFloat32(8, true), tiltY = v.getFloat32(12, true);
  const twist = v.getFloat32(16, true), width = v.getFloat32(20, true), height = v.getFloat32(24, true);
  const coalesced = v.getUint32(28, true);
  const validRec = Number.isFinite(pressure) && pressure >= 0 && pressure <= 1
    && Number.isFinite(tang) && tang >= -1 && tang <= 1
    && Number.isFinite(tiltX) && tiltX >= -90 && tiltX <= 90
    && Number.isFinite(tiltY) && tiltY >= -90 && tiltY <= 90
    && Number.isFinite(twist) && twist >= 0 && twist < 360
    && Number.isFinite(width) && width >= 0 && Number.isFinite(height) && height >= 0
    && coalesced <= NV_POINTER_MAX_COALESCED
    && len === NV_POINTER_EXT_SIZE + coalesced * NV_POINTER_SAMPLE_SIZE;
  if (!validRec) throw new EventError('invalidPointerExt', `event ${index} NvPointerExt out of range`);
  const evTsLo = evView.getUint32(base + EV.timestamp, true);
  const evTsHi = evView.getUint32(base + EV.timestamp + 4, true);
  let prevLo = 0, prevHi = 0;
  for (let i = 0; i < coalesced; i++) {
    const so = NV_POINTER_EXT_SIZE + i * NV_POINTER_SAMPLE_SIZE;
    const sLo = v.getUint32(so, true), sHi = v.getUint32(so + 4, true);
    const sx = v.getFloat32(so + 8, true), sy = v.getFloat32(so + 12, true), sp = v.getFloat32(so + 16, true);
    if (cmpU64(prevLo, prevHi, sLo, sHi) > 0 || cmpU64(sLo, sHi, evTsLo, evTsHi) > 0
      || !Number.isFinite(sx) || !Number.isFinite(sy) || !Number.isFinite(sp) || sp < 0 || sp > 1) {
      throw new EventError('invalidPointerExt', `event ${index} coalesced sample ${i} invalid`);
    }
    prevLo = sLo; prevHi = sHi;
  }
}

/** Whether `ev` is an OS trackpad sample kind (`Magnify` / `Rotate`). */
export function isTrackpadKind(ev: number): boolean {
  return ev === NV_INTERACTION_EVENT.MAGNIFY || ev === NV_INTERACTION_EVENT.ROTATE;
}

/** Trackpad `Magnify` / `Rotate` samples and `nv.gesture` events (Rust `validate_gesture_event`). */
export function validateGestureEvent(
  index: number, base: number, evView: DataView, flags: number, arena: Uint8Array, off: number, len: number,
): void {
  const tableLo = evView.getUint32(base + EV.table, true);
  const tableHi = evView.getUint32(base + EV.table + 4, true);
  const eventId = evView.getUint32(base + EV.event, true);
  const word = (i: number): number => evView.getUint32(base + EV.payload + 4 * i, true);
  const f32 = (i: number): number => f32FromBits(word(i));
  if (tableLo === NV_TABLE_GESTURE.lo && tableHi === NV_TABLE_GESTURE.hi) {
    const finite = (from: number, to: number): boolean => {
      for (let i = from; i < to; i++) if (!Number.isFinite(f32(i))) return false;
      return true;
    };
    const phaseWord = (i: number): boolean => word(i) <= NV_GESTURE_PHASE.CANCELLED;
    let kindOk: boolean;
    switch (eventId) {
      case NV_GESTURE_EVENT.TAP: case NV_GESTURE_EVENT.LONG_PRESS: kindOk = word(5) === 0 && len === 0; break;
      case NV_GESTURE_EVENT.PAN: kindOk = finite(3, 5) && (len === 0 || panExtValid(arena, off, len)); break;
      case NV_GESTURE_EVENT.SWIPE: kindOk = finite(4, 6) && len === 0; break;
      case NV_GESTURE_EVENT.PINCH: case NV_GESTURE_EVENT.ROTATE: kindOk = finite(3, 6) && len === 0; break;
      case NV_GESTURE_EVENT.STATE_CHANGE: {
        // `[from | touch_phase << 8, to, handle]` + `NvGestureTouch` records.
        const from = word(3) & ~(0xff << NV_GESTURE_TOUCH_SHIFT);
        const touch = (word(3) >>> NV_GESTURE_TOUCH_SHIFT) & 0xff;
        kindOk = from <= NV_GESTURE_PHASE.CANCELLED && touch <= NV_GESTURE_TOUCH_PHASE.CANCEL
          && phaseWord(4) && touchesValid(arena, off, len);
        break;
      }
      case NV_GESTURE_EVENT.CUSTOM: kindOk = true; break;
      default: kindOk = false;
    }
    const phase = (word(0) >>> NV_GESTURE_PHASE_SHIFT) & 0xff;
    if (!kindOk || phase > NV_GESTURE_PHASE.CANCELLED || !finite(1, 3)
      || (flags & (GESTURE_FRAMING_MASK | NV_EVENT_FLAG_RAW_POINTER)) !== 0) {
      throw new EventError('invalidGesture', `event ${index} malformed nv.gesture event`);
    }
    return;
  }
  if (tableLo !== NV_TABLE_INTERACTION.lo || tableHi !== NV_TABLE_INTERACTION.hi || !isTrackpadKind(eventId)) return;
  const delta = f32(2);
  const node = canonicalHandle(evView.getUint32(base + EV.node, true));
  const ok = Number.isFinite(f32(0)) && Number.isFinite(f32(1)) && Number.isFinite(delta)
    && (eventId === NV_INTERACTION_EVENT.ROTATE || delta > 0)
    && word(3) <= NV_TRACKPAD_PHASE.CANCELLED && word(4) === 0 && word(5) === 0
    && (flags & GESTURE_FRAMING_MASK) === 0 && len === 0
    && ((flags & NV_EVENT_FLAG_RAW_POINTER) === 0 || node === 0);
  if (!ok) throw new EventError('invalidTrackpad', `event ${index} malformed trackpad sample`);
}

/** Every component of the `NvPanExt` record at `arena[off..off + len]` is finite (exactly 16 bytes). */
function panExtValid(arena: Uint8Array, off: number, len: number): boolean {
  if (len !== NV_PAN_EXT_SIZE) return false;
  const v = new DataView(arena.buffer, arena.byteOffset + off, len);
  for (let i = 0; i < 4; i++) if (!Number.isFinite(v.getFloat32(i * 4, true))) return false;
  return true;
}

/** `arena[off..off + len]` is at most `NV_GESTURE_MAX_TOUCHES` whole `NvGestureTouch` records with
 * finite positions and known pointer types. */
function touchesValid(arena: Uint8Array, off: number, len: number): boolean {
  if (len % NV_GESTURE_TOUCH_SIZE !== 0 || len > NV_GESTURE_MAX_TOUCHES * NV_GESTURE_TOUCH_SIZE) return false;
  const v = new DataView(arena.buffer, arena.byteOffset + off, len);
  for (let o = 0; o < len; o += NV_GESTURE_TOUCH_SIZE) {
    if (!Number.isFinite(v.getFloat32(o, true)) || !Number.isFinite(v.getFloat32(o + 4, true))
      || v.getUint32(o + 12, true) > NV_POINTER_TYPE_TOUCH) return false;
  }
  return true;
}

const PASTE_FORBIDDEN_FLAGS = GESTURE_FRAMING_MASK | NV_EVENT_FLAG_RAW_POINTER | NV_EVENT_FLAG_SCRUB;
const PASTE_KNOWN_FLAGS = NV_PASTE_FLAG_HAS_TEXT | NV_PASTE_FLAG_HAS_HTML | NV_PASTE_FLAG_HAS_FILES | NV_PASTE_FLAG_TRUNCATED;
const VIS_KNOWN_FLAGS = NV_VISIBILITY_FLAG_VISIBLE | NV_VISIBILITY_FLAG_INITIAL;

/** Ingress validation for `InteractionEvent::Paste` and `LayoutEvent::Visibility` (mirrors Rust/C++). */
export function validatePasteAndVisibilityEvent(
  index: number, base: number, evView: DataView, flags: number, arena: Uint8Array, off: number, len: number,
): void {
  const tableLo = evView.getUint32(base + EV.table, true);
  const tableHi = evView.getUint32(base + EV.table + 4, true);
  const eventId = evView.getUint32(base + EV.event, true);
  const p0 = evView.getUint32(base + EV.payload, true);
  const p1 = evView.getUint32(base + EV.payload + 4, true);
  const p2 = evView.getUint32(base + EV.payload + 8, true);
  const p3 = evView.getUint32(base + EV.payload + 12, true);
  const p4 = evView.getUint32(base + EV.payload + 16, true);
  const p5 = evView.getUint32(base + EV.payload + 20, true);
  if (tableLo === NV_TABLE_LAYOUT.lo && tableHi === NV_TABLE_LAYOUT.hi && eventId === NV_LAYOUT_EVENT.VISIBILITY) {
    const ratio = f32FromBits(p1), vw = f32FromBits(p2), vh = f32FromBits(p3);
    if (len !== 0 || (flags & PASTE_FORBIDDEN_FLAGS) !== 0 || (p0 & ~VIS_KNOWN_FLAGS) !== 0
      || !Number.isFinite(ratio) || ratio < 0 || ratio > 1
      || !Number.isFinite(vw) || vw < 0 || !Number.isFinite(vh) || vh < 0 || p4 !== 0 || p5 !== 0) {
      throw new EventError('invalidVisibility', `event ${index} malformed visibility`);
    }
    return;
  }
  if (tableLo !== NV_TABLE_INTERACTION.lo || tableHi !== NV_TABLE_INTERACTION.hi || eventId !== NV_INTERACTION_EVENT.PASTE) return;
  if ((flags & PASTE_FORBIDDEN_FLAGS) !== 0) throw new EventError('conflictingFlags', `event ${index} forbidden paste flags`);
  if ((p0 & ~PASTE_KNOWN_FLAGS) !== 0 || p4 !== 0 || p5 !== 0 || p1 > NV_PASTE_MAX_FILES
    || (p2 > 0 && (p0 & NV_PASTE_FLAG_HAS_TEXT) === 0) || (p3 > 0 && (p0 & NV_PASTE_FLAG_HAS_HTML) === 0)
    || ((p1 > 0) !== ((p0 & NV_PASTE_FLAG_HAS_FILES) !== 0))) {
    throw new EventError('invalidPaste', `event ${index} invalid paste metadata`);
  }
  if (len > NV_PASTE_MAX_PAYLOAD_BYTES) {
    throw new EventError('pastePayloadTooLarge', `event ${index} paste payload ${len} > ${NV_PASTE_MAX_PAYLOAD_BYTES}`);
  }
  if (p1 === 0 && p2 === 0 && p3 === 0) {
    if (len !== 0) throw new EventError('invalidPaste', `event ${index} non-empty zero-payload paste`);
    return;
  }
  if (len < NV_PASTE_HEADER_BYTES) throw new EventError('invalidPaste', `event ${index} truncated paste header`);
  const dv = new DataView(arena.buffer, arena.byteOffset + off, len);
  if (dv.getUint32(0, true) !== NV_PASTE_WIRE_MAGIC || dv.getUint32(4, true) !== p2
    || dv.getUint32(8, true) !== p3 || dv.getUint32(12, true) !== p1) {
    throw new EventError('invalidPaste', `event ${index} paste header mismatch`);
  }
  let cur = NV_PASTE_HEADER_BYTES;
  const spanUtf8 = (n: number): void => {
    if (n > len - cur) throw new EventError('invalidPaste', `event ${index} paste span out of bounds`);
    if (n > 0 && !isValidUtf8(arena, off + cur, off + cur + n)) throw new EventError('invalidUtf8', `event ${index} invalid paste UTF-8`);
    cur += n;
  };
  spanUtf8(p2);
  spanUtf8(p3);
  for (let i = 0; i < p1; i++) {
    if (NV_PASTE_FILE_HEADER_BYTES > len - cur) throw new EventError('invalidPaste', `event ${index} truncated paste file header`);
    const nLen = dv.getUint32(cur, true), mLen = dv.getUint32(cur + 4, true), dLen = dv.getUint32(cur + 8, true);
    cur += NV_PASTE_FILE_HEADER_BYTES;
    spanUtf8(nLen);
    spanUtf8(mLen);
    if (dLen > len - cur) throw new EventError('invalidPaste', `event ${index} paste file data out of bounds`);
    cur += dLen;
  }
  if (cur !== len) throw new EventError('invalidPaste', `event ${index} trailing paste bytes`);
}
