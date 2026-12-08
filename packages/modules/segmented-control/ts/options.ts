/** Maximum number of segments permitted in one `nv.res.segmented_options` resource. */
export const NV_MAX_SEGMENTS = 32;

/** Maximum UTF-8 byte length permitted for any segment `value` or `label`. */
export const NV_MAX_SEGMENT_STR_BYTES = 1024;

/** Segment option flags bit 0: segment is disabled and cannot be selected. */
export const NV_SEGMENT_OPTION_FLAG_DISABLED = 1 << 0;

/** Sentinel `u32` event payload word indicating no segment is selected. */
export const NV_SEGMENT_NONE = 0xffff_ffff;

/** Decoded segment option entry from `nv.res.segmented_options`. */
export interface NvSegmentOption {
  readonly value: string;
  readonly label: string;
  readonly disabled: boolean;
}

const utf8Decoder = new TextDecoder('utf-8', { fatal: true });
const utf8Encoder = new TextEncoder();

/** Encodes an optional zero-based segment index into a `u32` `payload[0]` word. */
export function encodeSegmentIndex(index: number | null | undefined): number {
  if (index == null || !Number.isInteger(index) || index < 0 || index >= NV_SEGMENT_NONE) {
    return NV_SEGMENT_NONE;
  }
  return index >>> 0;
}

/** Decodes a `u32` `payload[0]` word into a zero-based segment index, or `null` for `NV_SEGMENT_NONE`. */
export function decodeSegmentIndex(word: number): number | null {
  const u = word >>> 0;
  return u === NV_SEGMENT_NONE ? null : u;
}

/** Maps a target-local normalized horizontal coordinate in `[0, 1]` to a segment index. */
export function segmentIndexFromNorm(normX: number, count: number, isRtl = false): number | null {
  if (count <= 0 || !Number.isFinite(normX)) return null;
  const clamped = normX < 0 ? 0 : normX > 1 ? 1 : normX;
  const logical = isRtl ? 1 - clamped : clamped;
  const idx = Math.floor(logical * count);
  return idx >= count ? count - 1 : idx;
}

/** Computes a 32-bit bitmask where bit `i` is set iff `options[i].disabled` is `true`. */
export function segmentDisabledMask(options: readonly NvSegmentOption[]): number {
  let mask = 0;
  const n = Math.min(options.length, NV_MAX_SEGMENTS);
  for (let i = 0; i < n; i++) {
    if (options[i]!.disabled) {
      mask = (mask | (1 << i)) >>> 0;
    }
  }
  return mask;
}

/** Resolves RTL-aware keyboard navigation (`ArrowLeft`, `ArrowRight`, `Home`, `End`). */
export function resolveSegmentNavKey(
  key: string,
  current: number | null,
  disabledMask: number,
  count: number,
  isRtl = false,
): number | null {
  const n = Math.min(count, NV_MAX_SEGMENTS);
  if (n <= 0) return null;
  const isEnabled = (i: number): boolean => i >= 0 && i < n && ((disabledMask >>> i) & 1) === 0;
  const firstEnabled = (): number | null => {
    for (let i = 0; i < n; i++) if (isEnabled(i)) return i;
    return null;
  };
  const lastEnabled = (): number | null => {
    for (let i = n - 1; i >= 0; i--) if (isEnabled(i)) return i;
    return null;
  };
  if (key === 'Home') return firstEnabled();
  if (key === 'End') return lastEnabled();
  if (key === 'ArrowRight' || key === 'ArrowLeft') {
    const forward = (key === 'ArrowRight') !== isRtl;
    if (current == null || current < 0 || current >= n) {
      return forward ? firstEnabled() : lastEnabled();
    }
    for (let step = 1; step <= n; step++) {
      const candidate = forward ? (current + step) % n : (current + n - (step % n)) % n;
      if (isEnabled(candidate)) return candidate;
    }
    return null;
  }
  return null;
}

function readStrWords(
  bytes: Uint8Array,
  view: DataView,
  totalWords: number,
  pos: number,
): { text: string; nextPos: number } | null {
  if (pos >= totalWords) return null;
  const byteLen = view.getUint32(pos * 4, true);
  if (byteLen > NV_MAX_SEGMENT_STR_BYTES) return null;
  const wordLen = (byteLen + 3) >>> 2;
  if (pos + 1 + wordLen > totalWords) return null;
  const startByte = (pos + 1) * 4;
  const endByte = startByte + byteLen;
  const paddedEnd = startByte + wordLen * 4;
  for (let b = endByte; b < paddedEnd; b++) {
    if (bytes[b] !== 0) return null;
  }
  if (byteLen === 0) {
    return { text: '', nextPos: pos + 1 + wordLen };
  }
  try {
    const text = utf8Decoder.decode(bytes.subarray(startByte, endByte));
    return { text, nextPos: pos + 1 + wordLen };
  } catch {
    return null;
  }
}

/** Strictly validates and decodes an `nv.res.segmented_options` little-endian buffer. */
export function decodeSegmentedOptions(bytes: Uint8Array): readonly NvSegmentOption[] | null {
  if (bytes.byteLength < 4 || (bytes.byteLength & 3) !== 0) return null;
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const totalWords = bytes.byteLength >>> 2;
  const count = view.getUint32(0, true);
  if (count > NV_MAX_SEGMENTS) return null;
  if (count === 0) return totalWords === 1 ? Object.freeze([]) : null;

  const out: NvSegmentOption[] = [];
  let pos = 1;
  for (let i = 0; i < count; i++) {
    if (pos >= totalWords) return null;
    const flags = view.getUint32(pos * 4, true);
    if ((flags & ~NV_SEGMENT_OPTION_FLAG_DISABLED) !== 0) return null;
    pos++;

    const val = readStrWords(bytes, view, totalWords, pos);
    if (val === null) return null;
    pos = val.nextPos;

    const lbl = readStrWords(bytes, view, totalWords, pos);
    if (lbl === null) return null;
    pos = lbl.nextPos;

    out.push({
      value: val.text,
      label: lbl.text,
      disabled: (flags & NV_SEGMENT_OPTION_FLAG_DISABLED) !== 0,
    });
  }
  if (pos !== totalWords) return null;
  return Object.freeze(out);
}

/** Encodes segment options into canonical `nv.res.segmented_options` little-endian bytes. */
export function encodeSegmentedOptions(items: readonly NvSegmentOption[]): Uint8Array | null {
  if (items.length > NV_MAX_SEGMENTS) return null;
  const vals: Uint8Array[] = [];
  const lbls: Uint8Array[] = [];
  let totalWords = 1;
  for (const item of items) {
    const vb = utf8Encoder.encode(item.value);
    const lb = utf8Encoder.encode(item.label);
    if (vb.byteLength > NV_MAX_SEGMENT_STR_BYTES || lb.byteLength > NV_MAX_SEGMENT_STR_BYTES) {
      return null;
    }
    vals.push(vb);
    lbls.push(lb);
    totalWords += 1 + (1 + ((vb.byteLength + 3) >>> 2)) + (1 + ((lb.byteLength + 3) >>> 2));
  }
  const out = new Uint8Array(totalWords * 4);
  const view = new DataView(out.buffer);
  view.setUint32(0, items.length, true);
  let pos = 1;
  for (let i = 0; i < items.length; i++) {
    view.setUint32(pos * 4, items[i]!.disabled ? NV_SEGMENT_OPTION_FLAG_DISABLED : 0, true);
    pos++;
    const vb = vals[i]!;
    view.setUint32(pos * 4, vb.byteLength, true);
    out.set(vb, (pos + 1) * 4);
    pos += 1 + ((vb.byteLength + 3) >>> 2);
    const lb = lbls[i]!;
    view.setUint32(pos * 4, lb.byteLength, true);
    out.set(lb, (pos + 1) * 4);
    pos += 1 + ((lb.byteLength + 3) >>> 2);
  }
  return out;
}
