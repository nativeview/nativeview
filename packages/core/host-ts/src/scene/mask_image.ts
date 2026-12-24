/**
 * Zero-copy validator and decoder for `nv.res.mask_image` (`Visual::mask_image`),
 * `MaskMode` (`Alpha | Luminance`), and `BlendMode` (`0..=16`),
 * word-identical to Rust `nativeview_tables::tables::MaskImageRes`.
 */
import {
  NV_MASK_IMAGE_CONIC_HDR_WORDS,
  NV_MASK_IMAGE_IMAGE_HDR_WORDS,
  NV_MASK_IMAGE_LINEAR_HDR_WORDS,
  NV_MASK_IMAGE_MAX_STOPS,
  NV_MASK_IMAGE_MAX_URI_BYTES,
  NV_MASK_IMAGE_MIN_STOPS,
  NV_MASK_IMAGE_MODE_MASK,
  NV_MASK_IMAGE_MODE_SHIFT,
  NV_MASK_IMAGE_RADIAL_HDR_WORDS,
  NV_MASK_IMAGE_RESERVED_MASK,
  NV_MASK_IMAGE_TAG_CONIC,
  NV_MASK_IMAGE_TAG_IMAGE,
  NV_MASK_IMAGE_TAG_LINEAR,
  NV_MASK_IMAGE_TAG_MASK,
  NV_MASK_IMAGE_TAG_RADIAL,
  NV_MASK_MODE_LUMINANCE,
  NV_MASK_MODE_MAX,
  NV_OVERRIDE_MIX_BLEND_MODE_MAX,
} from '../generated/nv_abi.generated.ts';
import { VisualTable } from '../generated/nv_tables.generated.ts';

/** Resource kind key of `nv.res.mask_image` (`MaskImageRes::KIND`). */
export const NV_MASK_IMAGE_KIND = VisualTable.resourceKinds.maskImage;

/** Returns `true` when `raw` is a valid `BlendMode` discriminant (`0..=16`). */
export function isValidBlendMode(raw: number): boolean {
  return Number.isInteger(raw) && raw >= 0 && raw <= NV_OVERRIDE_MIX_BLEND_MODE_MAX;
}

/** Zero-copy view over a validated `nv.res.mask_image` payload. */
export interface MaskImageView {
  readonly tag: number;
  readonly mode: number;
  readonly isLuminance: boolean;
  readonly angleDeg: number;
  readonly cx: number;
  readonly cy: number;
  readonly rx: number;
  readonly ry: number;
  readonly startAngleRad: number;
  readonly stopCount: number;
  readonly uri: string | null;
  stopOffset(index: number): number;
  stopColor(index: number): number;
}

const UTF8_STRICT = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true });

function validateStops(view: DataView, totalWords: number, hdrW: number, count: number): boolean {
  if (count < NV_MASK_IMAGE_MIN_STOPS || count > NV_MASK_IMAGE_MAX_STOPS) return false;
  if (totalWords !== hdrW + count * 2) return false;
  let prev = 0;
  for (let i = 0; i < count; i++) {
    const off = view.getFloat32((hdrW + i * 2) * 4, true);
    if (!Number.isFinite(off) || off < 0 || off > 1 || off < prev) return false;
    prev = off;
  }
  return true;
}

function startsWithUtf8BomOrWs(raw: Uint8Array, off: number): boolean {
  const rem = raw.byteLength - off;
  if (rem >= 3 && raw[off] === 0xef && raw[off + 1] === 0xbb && raw[off + 2] === 0xbf) return true;
  if (rem >= 2 && raw[off] === 0xc2 && (raw[off + 1] === 0x85 || raw[off + 1] === 0xa0)) return true;
  if (rem >= 3 && raw[off] === 0xe1 && raw[off + 1] === 0x9a && raw[off + 2] === 0x80) return true;
  if (rem >= 3 && raw[off] === 0xe2 && raw[off + 1] === 0x80) {
    const b2 = raw[off + 2]!;
    if ((b2 >= 0x80 && b2 <= 0x8a) || b2 === 0xa8 || b2 === 0xa9 || b2 === 0xaf) return true;
  }
  if (rem >= 3 && raw[off] === 0xe2 && raw[off + 1] === 0x81 && raw[off + 2] === 0x9f) return true;
  if (rem >= 3 && raw[off] === 0xe3 && raw[off + 1] === 0x80 && raw[off + 2] === 0x80) return true;
  return false;
}

function startsWithAsciiCI(raw: Uint8Array, off: number, prefix: string): boolean {
  if (raw.byteLength - off < prefix.length) return false;
  for (let i = 0; i < prefix.length; i++) {
    let a = raw[off + i]!;
    if (a >= 0x41 && a <= 0x5a) a += 0x20;
    if (a !== prefix.charCodeAt(i)) return false;
  }
  return true;
}

function isValidMaskUriBytes(raw: Uint8Array): boolean {
  if (raw.byteLength === 0 || raw.byteLength > NV_MASK_IMAGE_MAX_URI_BYTES) return false;
  if (raw.byteLength >= 3 && raw[0] === 0xef && raw[1] === 0xbb && raw[2] === 0xbf) return false;
  for (let i = 0; i < raw.byteLength; i++) {
    const ch = raw[i]!;
    if (ch < 0x20 || ch === 0x7f || ch === 0x29 || ch === 0x22 || ch === 0x27 || ch === 0x5c) {
      return false;
    }
    if (ch === 0x3c && i + 1 < raw.byteLength && raw[i + 1] === 0x2f) return false;
  }
  let trim = 0;
  while (trim < raw.byteLength && raw[trim] === 0x20) trim++;
  if (trim === raw.byteLength || startsWithUtf8BomOrWs(raw, trim)) return false;
  if (startsWithAsciiCI(raw, trim, 'javascript:') || startsWithAsciiCI(raw, trim, 'vbscript:')) {
    return false;
  }
  if (startsWithAsciiCI(raw, trim, 'data:')) {
    let mime = trim + 5;
    while (mime < raw.byteLength && raw[mime] === 0x20) mime++;
    if (startsWithAsciiCI(raw, mime, 'text/html') || startsWithAsciiCI(raw, mime, 'application/xhtml')) {
      return false;
    }
  }
  return true;
}

function makeView(
  tag: number,
  mode: number,
  angleDeg: number,
  cx: number,
  cy: number,
  rx: number,
  ry: number,
  startAngleRad: number,
  stopCount: number,
  stopsView: DataView | null,
  stopsByteOffset: number,
  uri: string | null,
): MaskImageView {
  return {
    tag,
    mode,
    isLuminance: mode === NV_MASK_MODE_LUMINANCE,
    angleDeg,
    cx,
    cy,
    rx,
    ry,
    startAngleRad,
    stopCount,
    uri,
    stopOffset(index: number): number {
      if (stopsView === null || index < 0 || index >= stopCount) return 0;
      return stopsView.getFloat32(stopsByteOffset + index * 8, true);
    },
    stopColor(index: number): number {
      if (stopsView === null || index < 0 || index >= stopCount) return 0;
      return stopsView.getUint32(stopsByteOffset + index * 8 + 4, true);
    },
  };
}

/** Validates and decodes an `nv.res.mask_image` payload; returns `null` when malformed. */
export function decodeMaskImage(bytes: Uint8Array): MaskImageView | null {
  if ((bytes.byteLength & 3) !== 0 || bytes.byteLength < 4) return null;
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const words = bytes.byteLength >>> 2;
  const hdr = view.getUint32(0, true);
  if ((hdr & NV_MASK_IMAGE_RESERVED_MASK) !== 0) return null;
  const mode = (hdr & NV_MASK_IMAGE_MODE_MASK) >>> NV_MASK_IMAGE_MODE_SHIFT;
  if (mode > NV_MASK_MODE_MAX) return null;
  const tag = hdr & NV_MASK_IMAGE_TAG_MASK;

  switch (tag) {
    case NV_MASK_IMAGE_TAG_LINEAR: {
      if (words < NV_MASK_IMAGE_LINEAR_HDR_WORDS) return null;
      const angle = view.getFloat32(4, true);
      const count = view.getUint32(8, true);
      if (!Number.isFinite(angle)) return null;
      if (!validateStops(view, words, NV_MASK_IMAGE_LINEAR_HDR_WORDS, count)) return null;
      return makeView(tag, mode, angle, 0.5, 0.5, 1, 1, 0, count, view, NV_MASK_IMAGE_LINEAR_HDR_WORDS * 4, null);
    }
    case NV_MASK_IMAGE_TAG_RADIAL: {
      if (words < NV_MASK_IMAGE_RADIAL_HDR_WORDS) return null;
      const cx = view.getFloat32(4, true);
      const cy = view.getFloat32(8, true);
      const rx = view.getFloat32(12, true);
      const ry = view.getFloat32(16, true);
      const count = view.getUint32(20, true);
      if (!Number.isFinite(cx) || !Number.isFinite(cy) || !Number.isFinite(rx) || !Number.isFinite(ry)) return null;
      if (rx < 0 || ry < 0) return null;
      if (!validateStops(view, words, NV_MASK_IMAGE_RADIAL_HDR_WORDS, count)) return null;
      return makeView(tag, mode, 180, cx, cy, rx, ry, 0, count, view, NV_MASK_IMAGE_RADIAL_HDR_WORDS * 4, null);
    }
    case NV_MASK_IMAGE_TAG_CONIC: {
      if (words < NV_MASK_IMAGE_CONIC_HDR_WORDS) return null;
      const cx = view.getFloat32(4, true);
      const cy = view.getFloat32(8, true);
      const startRad = view.getFloat32(12, true);
      const count = view.getUint32(16, true);
      if (!Number.isFinite(cx) || !Number.isFinite(cy) || !Number.isFinite(startRad)) return null;
      if (!validateStops(view, words, NV_MASK_IMAGE_CONIC_HDR_WORDS, count)) return null;
      return makeView(tag, mode, 180, cx, cy, 1, 1, startRad, count, view, NV_MASK_IMAGE_CONIC_HDR_WORDS * 4, null);
    }
    case NV_MASK_IMAGE_TAG_IMAGE: {
      if (words < NV_MASK_IMAGE_IMAGE_HDR_WORDS) return null;
      const byteLen = view.getUint32(4, true);
      if (byteLen === 0 || byteLen > NV_MASK_IMAGE_MAX_URI_BYTES) return null;
      const uriWords = (byteLen + 3) >>> 2;
      if (words !== NV_MASK_IMAGE_IMAGE_HDR_WORDS + uriWords) return null;
      const base = NV_MASK_IMAGE_IMAGE_HDR_WORDS * 4;
      for (let pad = byteLen; pad < uriWords * 4; pad++) {
        if (bytes[base + pad] !== 0) return null;
      }
      const raw = bytes.subarray(base, base + byteLen);
      if (!isValidMaskUriBytes(raw)) return null;
      let uri: string;
      try {
        uri = UTF8_STRICT.decode(raw);
      } catch {
        return null;
      }
      return makeView(tag, mode, 180, 0.5, 0.5, 1, 1, 0, 0, null, 0, uri);
    }
    default:
      return null;
  }
}
