/**
 * Zero-copy validator/decoder and canonical encoder for flat UTF-8 text resources
 * (`nv.res.text`, `nativeview_store::TextRes`), word-identical to Rust:
 * `[byte_len: u32, zero_padded_utf8_words...]`.
 */
import { decodeUtf8Strict, encodeUtf8Strict, isValidUtf8 } from '../codec/utf8.ts';
import { NV_RES_TEXT_MAX_BYTES } from '../generated/nv_abi.generated.ts';
import { TypographyTable } from '../generated/nv_tables.generated.ts';

/** Resource kind key of `nv.res.text` (`TextRes::KIND`). */
export const NV_TEXT_RES_KIND = TypographyTable.resourceKinds.fontFamily;

/**
 * Validates an `nv.res.text` payload and returns a zero-copy `Uint8Array` subarray view over its
 * UTF-8 bytes, or `null` on malformed alignment, lying length, non-zero pad bytes, oversized
 * length, or invalid UTF-8.
 */
export function decodeTextResBytes(bytes: Uint8Array): Uint8Array | null {
  if ((bytes.byteLength & 3) !== 0 || bytes.byteLength < 4) return null;
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const byteLen = view.getUint32(0, true);
  if (byteLen > NV_RES_TEXT_MAX_BYTES) return null;
  const padded = (byteLen + 3) & ~3;
  if (bytes.byteLength !== 4 + padded) return null;
  for (let i = 4 + byteLen; i < bytes.byteLength; i++) {
    if (bytes[i] !== 0) return null;
  }
  if (byteLen === 0) return bytes.subarray(4, 4);
  if (!isValidUtf8(bytes, 4, 4 + byteLen)) return null;
  return bytes.subarray(4, 4 + byteLen);
}

/** Validates and decodes an `nv.res.text` payload into a string, or `null` if malformed. */
export function decodeTextRes(bytes: Uint8Array): string | null {
  const slice = decodeTextResBytes(bytes);
  if (slice === null) return null;
  if (slice.byteLength === 0) return '';
  return decodeUtf8Strict(slice);
}

/** Encodes `text` into canonical `nv.res.text` bytes, returning `null` if over `NV_RES_TEXT_MAX_BYTES`. */
export function encodeTextRes(text: string): Uint8Array | null {
  const utf8 = encodeUtf8Strict(text);
  if (utf8.byteLength > NV_RES_TEXT_MAX_BYTES) return null;
  const padded = (utf8.byteLength + 3) & ~3;
  const out = new Uint8Array(4 + padded);
  new DataView(out.buffer, out.byteOffset, 4).setUint32(0, utf8.byteLength, true);
  out.set(utf8, 4);
  return out;
}
