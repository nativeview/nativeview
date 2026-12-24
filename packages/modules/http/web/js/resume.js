// @ts-check
/**
 * Resume-token codec, `Content-Range` parsing, `NvHttpPolicy` progress throttling,
 * and byte-buffer helpers for browser transfers.
 */

import { NvHttpPolicy } from './nv_http_policy.generated.js';
import { HttpStatus, httpStatusError } from './request.js';

export const TransferStateCode = Object.freeze({
  Queued: 0,
  WaitingForConnectivity: 1,
  Running: 2,
  Paused: 3,
  Completed: 4,
  Failed: 5,
  Cancelled: 6,
});

/**
 * @typedef {{
 *   v: 1,
 *   url: string,
 *   etag: string | null,
 *   lastModified: string | null,
 *   bytesWritten: number,
 *   destPath: string,
 *   totalBytes: number | null,
 *   partialKey: string,
 * }} DecodedResumeToken
 */

const UTF8_ENC = new TextEncoder();
const UTF8_DEC = new TextDecoder();

/**
 * Encodes a resumable transfer token to UTF-8 JSON bytes.
 * @param {DecodedResumeToken} token
 * @returns {Uint8Array}
 */
export function encodeResumeToken(token) {
  return UTF8_ENC.encode(JSON.stringify(token));
}

/**
 * Decodes and validates a resume token returned by `pauseTransfer`.
 * @param {Uint8Array} bytes
 * @returns {DecodedResumeToken}
 */
export function decodeResumeToken(bytes) {
  if (!(bytes instanceof Uint8Array) || bytes.byteLength === 0) {
    throw httpStatusError(HttpStatus.Codec, 'empty resume token');
  }
  let parsed;
  try {
    parsed = JSON.parse(UTF8_DEC.decode(bytes));
  } catch {
    throw httpStatusError(HttpStatus.Codec, 'malformed resume token');
  }
  if (
    !parsed ||
    typeof parsed !== 'object' ||
    parsed.v !== 1 ||
    typeof parsed.url !== 'string' ||
    parsed.url.length === 0 ||
    typeof parsed.destPath !== 'string' ||
    typeof parsed.bytesWritten !== 'number' ||
    !Number.isFinite(parsed.bytesWritten) ||
    parsed.bytesWritten < 0
  ) {
    throw httpStatusError(HttpStatus.Codec, 'invalid resume token fields');
  }
  return {
    v: 1,
    url: parsed.url,
    etag: typeof parsed.etag === 'string' && parsed.etag.length > 0 ? parsed.etag : null,
    lastModified:
      typeof parsed.lastModified === 'string' && parsed.lastModified.length > 0
        ? parsed.lastModified
        : null,
    bytesWritten: Math.trunc(parsed.bytesWritten),
    destPath: parsed.destPath,
    totalBytes:
      typeof parsed.totalBytes === 'number' && Number.isFinite(parsed.totalBytes)
        ? Math.trunc(parsed.totalBytes)
        : null,
    partialKey: typeof parsed.partialKey === 'string' ? parsed.partialKey : parsed.destPath,
  };
}

/**
 * Parses RFC 9110 `Content-Range: bytes <start>-<end>/<total|*>`.
 * @param {string | null | undefined} header
 * @returns {{ start: number, end: number, total: number | null } | null}
 */
export function parseContentRange(header) {
  if (typeof header !== 'string') return null;
  const m = /^bytes\s+(\d+)-(\d+)\/(\d+|\*)$/i.exec(header.trim());
  if (!m) return null;
  const start = Number(m[1]);
  const end = Number(m[2]);
  const total = m[3] === '*' ? null : Number(m[3]);
  if (!Number.isFinite(start) || !Number.isFinite(end) || end < start) return null;
  if (total !== null && !Number.isFinite(total)) return null;
  return { start, end, total };
}

/**
 * Checks whether a progress event should be emitted under `NvHttpPolicy` throttling.
 * @param {number} lastEmitMs
 * @param {number} lastEmitBytes
 * @param {number} nowMs
 * @param {number} currentBytes
 * @returns {boolean}
 */
export function shouldEmitTransferProgress(lastEmitMs, lastEmitBytes, nowMs, currentBytes) {
  if (currentBytes <= lastEmitBytes && lastEmitMs >= 0) return false;
  if (lastEmitMs < 0) return currentBytes > 0;
  return (
    nowMs - lastEmitMs >= NvHttpPolicy.progressMinIntervalMs ||
    currentBytes - lastEmitBytes >= NvHttpPolicy.progressMinBytesDelta
  );
}

/**
 * Concatenates chunk views into one `Uint8Array<ArrayBuffer>`.
 * @param {Uint8Array[]} chunks
 * @param {number} totalLen
 * @returns {Uint8Array<ArrayBuffer>}
 */
export function concatChunks(chunks, totalLen) {
  if (totalLen === 0) return new Uint8Array(0);
  if (chunks.length === 1 && chunks[0] && chunks[0].byteLength === totalLen) {
    const only = chunks[0];
    return /** @type {Uint8Array<ArrayBuffer>} */ (
      only.buffer instanceof ArrayBuffer &&
      only.byteOffset === 0 &&
      only.byteLength === only.buffer.byteLength
        ? only
        : new Uint8Array(only)
    );
  }
  const out = new Uint8Array(totalLen);
  let off = 0;
  for (const c of chunks) {
    out.set(c, off);
    off += c.byteLength;
  }
  return out;
}

/**
 * Constant-time equality check for 32-byte SHA-256 digests.
 * @param {Uint8Array} a
 * @param {Uint8Array} b
 * @returns {boolean}
 */
export function bytesEqual(a, b) {
  if (a.byteLength !== b.byteLength) return false;
  let diff = 0;
  for (let i = 0; i < a.byteLength; i += 1) {
    diff |= (a[i] ?? 0) ^ (b[i] ?? 0);
  }
  return diff === 0;
}
